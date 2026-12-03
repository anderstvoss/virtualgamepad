//! Demo controller service worker and bounded service-gap metrics.

use super::{
    OUTPUT_LOG_LIMIT, ReverseIndicators, audio_lab, audio_topology,
    editor::{self, Command, ControllerView},
    motion_worker_interval,
};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, mpsc},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub(super) const SERVICE_GAP_HISTORY_LIMIT: usize = 4_096;
pub(super) const SERVICE_GAP_PERCENTILE_REFRESH: Duration = Duration::from_millis(250);

#[derive(Clone)]
pub(super) struct ServiceMetrics {
    pub(super) cycles: u64,
    pub(super) max_gap: Duration,
    pub(super) omitted_logs: u64,
    pub(super) last_service: Option<Instant>,
    pub(super) gap_history: Arc<Mutex<VecDeque<(Instant, Duration)>>>,
}

impl Default for ServiceMetrics {
    fn default() -> Self {
        Self {
            cycles: 0,
            max_gap: Duration::ZERO,
            omitted_logs: 0,
            last_service: None,
            gap_history: Arc::new(Mutex::new(VecDeque::new())),
        }
    }
}
impl ServiceMetrics {
    pub(super) fn record(&mut self, now: Instant) {
        if let Some(previous) = self.last_service {
            let gap = now.saturating_duration_since(previous);
            self.max_gap = self.max_gap.max(gap);
            if let Ok(mut history) = self.gap_history.lock() {
                history.push_back((now, gap));
                if history.len() > SERVICE_GAP_HISTORY_LIMIT {
                    history.pop_front();
                }
            }
        }
        self.last_service = Some(now);
        self.cycles = self.cycles.saturating_add(1);
    }
    fn omit(&mut self, count: usize) {
        self.omitted_logs = self
            .omitted_logs
            .saturating_add(u64::try_from(count).unwrap_or(u64::MAX));
    }
}

pub(super) fn service_gap_percentiles(
    metrics: &ServiceMetrics,
    period_seconds: u32,
) -> Option<[Duration; 3]> {
    let cutoff = Instant::now().checked_sub(Duration::from_secs(u64::from(period_seconds)));
    let mut gaps: Vec<Duration> = metrics
        .gap_history
        .lock()
        .ok()?
        .iter()
        .filter(|(at, _)| period_seconds == 0 || cutoff.is_none_or(|cutoff| *at >= cutoff))
        .map(|(_, gap)| *gap)
        .collect();
    if gaps.is_empty() {
        return None;
    }
    gaps.sort_unstable();
    let percentile = |numerator: usize, denominator: usize| {
        let index = (gaps.len() * numerator)
            .div_ceil(denominator)
            .saturating_sub(1);
        gaps[index]
    };
    Some([
        percentile(90, 100),
        percentile(99, 100),
        percentile(999, 1_000),
    ])
}

#[derive(Default)]
pub(super) struct ServiceGapPercentileCache {
    pub(super) controller_id: Option<u64>,
    pub(super) period_seconds: u32,
    pub(super) updated_at: Option<Instant>,
    values: Option<[Duration; 3]>,
}

impl ServiceGapPercentileCache {
    pub(super) fn get(
        &mut self,
        controller_id: u64,
        metrics: &ServiceMetrics,
        period_seconds: u32,
        now: Instant,
    ) -> Option<[Duration; 3]> {
        let cache_is_fresh = self.controller_id == Some(controller_id)
            && self.period_seconds == period_seconds
            && self.updated_at.is_some_and(|updated_at| {
                now.duration_since(updated_at) < SERVICE_GAP_PERCENTILE_REFRESH
            });
        if !cache_is_fresh {
            self.controller_id = Some(controller_id);
            self.period_seconds = period_seconds;
            self.updated_at = Some(now);
            self.values = service_gap_percentiles(metrics, period_seconds);
        }
        self.values
    }
}

#[derive(Default)]
pub(super) struct WorkerDisplay {
    pub(super) snapshot: Option<ControllerView>,
    pub(super) applied: u64,
    pub(super) logs: Vec<String>,
    pub(super) metrics: ServiceMetrics,
    pub(super) indicators: ReverseIndicators,
    pub(super) backend_healthy: Option<bool>,
    pub(super) audio: Option<audio_lab::View>,
}

pub(super) struct ServiceWorker<C> {
    pub(super) edits: mpsc::SyncSender<(u64, Vec<Command<C>>)>,
    pub(super) audio_actions: mpsc::SyncSender<audio_lab::Action>,
    pub(super) stop: mpsc::Sender<()>,
    pub(super) failure: mpsc::Receiver<String>,
    pub(super) display: Arc<Mutex<WorkerDisplay>>,
    handle: JoinHandle<C>,
}

pub(super) fn worker_failure(receiver: &mpsc::Receiver<String>) -> Option<String> {
    match receiver.try_recv() {
        Ok(error) => Some(error),
        Err(mpsc::TryRecvError::Empty) => None,
        Err(mpsc::TryRecvError::Disconnected) => {
            Some("controller worker exited unexpectedly".into())
        }
    }
}

impl<C> ServiceWorker<C> {
    pub(super) fn stop(self) -> Option<C> {
        let _ = self.stop.send(());
        self.handle.join().ok()
    }
}

pub(super) fn retain_terminal<C>(worker: &mut Option<ServiceWorker<C>>, terminal: &mut Option<C>) {
    if let Some(worker) = worker.take() {
        *terminal = worker.stop();
    }
}

pub(super) trait ServicedController: Send + Sized {
    fn audio(&mut self) -> Option<&mut virtualgamepad::ControllerAudio> {
        None
    }
    fn audio_cycle(
        &mut self,
        activity: &mut audio_lab::Activity,
        router: &mut audio_lab::AudioRouter,
        action: Option<audio_lab::Action>,
    ) -> Result<(), String> {
        if let Some(audio) = self.audio() {
            audio_lab::cycle(audio, activity, router, action)
                .map_err(|error| audio_lab::error_message(&error))?;
        }
        Ok(())
    }
    fn backend_healthy(&mut self) -> bool {
        true
    }

    fn snapshot(&mut self) -> Option<ControllerView> {
        None
    }
    fn commit_edits(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn apply(&mut self, edits: Vec<Command<Self>>) -> Result<(), String> {
        if edits.len() > editor::EDIT_LIMIT {
            return Err("native edit batch exceeded its bound".into());
        }
        for edit in edits {
            edit(self)?;
        }
        self.commit_edits()
    }
    fn neutralize(&mut self) -> Result<(), String>;
    fn refresh(&mut self) -> Result<(), String>;
    fn service(
        &mut self,
        log: &mut Vec<String>,
        indicators: &mut ReverseIndicators,
    ) -> Result<(), String>;
    fn deadline(&self) -> Option<Duration>;
    fn close(&mut self);
}
pub(super) fn release_inputs<C: ServicedController + 'static>() -> Command<C> {
    Box::new(ServicedController::neutralize)
}

pub(super) fn service_cycle<C: ServicedController>(
    controller: &mut C,
    now: Duration,
    next_motion: &mut Duration,
    logs: &mut Vec<String>,
    indicators: &mut ReverseIndicators,
) -> Result<Duration, String> {
    if now >= *next_motion {
        controller.refresh()?;
        *next_motion = now.saturating_add(motion_worker_interval());
    }
    controller.service(logs, indicators)?;
    Ok(controller
        .deadline()
        .unwrap_or(motion_worker_interval())
        .min(next_motion.saturating_sub(now)))
}

pub(super) fn publish_display(
    display: &mut WorkerDisplay,
    logs: Vec<String>,
    indicators: &ReverseIndicators,
) {
    display.logs.extend(logs);
    let excess = display.logs.len().saturating_sub(OUTPUT_LOG_LIMIT);
    display.logs.drain(..excess);
    display.indicators = indicators.clone();
}

pub(super) fn label_output_logs(label: &str, logs: &mut [String]) {
    for log in logs {
        *log = format!("{label}: {log}");
    }
}

#[cfg(test)]
pub(super) fn spawn_service_worker<C: ServicedController + 'static>(
    controller: C,
) -> ServiceWorker<C> {
    spawn_service_worker_with_label(
        controller,
        "Controller".into(),
        audio_topology::ControllerFamily::DualSense,
        audio_lab::HostBackend::default(),
    )
}

pub(super) fn spawn_service_worker_with_label<C: ServicedController + 'static>(
    mut controller: C,
    log_label: String,
    audio_family: audio_topology::ControllerFamily,
    audio_backend: audio_lab::HostBackend,
) -> ServiceWorker<C> {
    let (stop_sender, stop_receiver) = mpsc::channel();
    let (edit_sender, edit_receiver) = mpsc::sync_channel::<(u64, Vec<Command<C>>)>(1);
    let (failure_sender, failure_receiver) = mpsc::sync_channel(1);
    let (audio_sender, audio_receiver) = mpsc::sync_channel(1);
    let display = Arc::new(Mutex::new(WorkerDisplay::default()));
    let worker_display = Arc::clone(&display);

    let handle = thread::spawn(move || {
        let start = Instant::now();
        let mut next_motion = Duration::ZERO;
        let mut delay = Duration::ZERO;
        let mut indicators = ReverseIndicators::default();
        let mut metrics = ServiceMetrics::default();
        let mut applied = 0;
        let mut audio_activity = audio_lab::Activity::default();
        let mut audio_router = audio_lab::AudioRouter::default();
        loop {
            match stop_receiver.recv_timeout(delay) {
                Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            let mut logs = Vec::new();
            let result = (|| {
                // At most one bounded edit batch per service cycle. Stop has a
                // separate channel and is checked before queued input.
                if let Ok((sequence, edits)) = edit_receiver.try_recv() {
                    controller.apply(edits)?;
                    applied = sequence;
                }
                let delay = service_cycle(
                    &mut controller,
                    start.elapsed(),
                    &mut next_motion,
                    &mut logs,
                    &mut indicators,
                )?;
                let action = audio_receiver.try_recv().ok();
                if controller.audio().is_some() {
                    audio_activity.initialize_for_family(audio_family, audio_backend);
                }
                controller.audio_cycle(&mut audio_activity, &mut audio_router, action)?;
                Ok(delay.min(controller.deadline().unwrap_or(delay)))
            })();
            label_output_logs(&log_label, &mut logs);
            let backend_healthy = controller.backend_healthy();
            // Optional UI output never owns or delays protocol replies.
            metrics.record(Instant::now());
            if let Ok(mut display) = worker_display.try_lock() {
                metrics.omit(
                    display
                        .logs
                        .len()
                        .saturating_add(logs.len())
                        .saturating_sub(OUTPUT_LOG_LIMIT),
                );
                publish_display(&mut display, logs, &indicators);
                display.metrics = metrics.clone();
                display.snapshot = controller.snapshot();
                display.applied = applied;
                display.backend_healthy = Some(backend_healthy);
                display.audio = controller
                    .audio()
                    .map(|audio| audio_lab::snapshot(audio, &audio_activity));
            } else {
                metrics.omit(logs.len());
            }
            match result {
                Ok(next) => delay = next.min(next_motion.saturating_sub(start.elapsed())),
                Err(error) => {
                    let _ = failure_sender.try_send(error);
                    break;
                }
            }
        }
        // Stop or failure closes immediately, even when the UI never repaints.
        controller.close();
        if let Ok(mut display) = worker_display.try_lock() {
            display.audio = controller
                .audio()
                .map(|audio| audio_lab::snapshot(audio, &audio_activity));
        }
        controller
    });
    ServiceWorker {
        edits: edit_sender,
        audio_actions: audio_sender,
        stop: stop_sender,
        failure: failure_receiver,
        display,
        handle,
    }
}
