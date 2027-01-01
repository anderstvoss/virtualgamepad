//! Conventional evdev effect policy shared explicitly by the curated controllers.
//! Providers decode the ABI and complete ioctls; this module owns acceptance.
use super::ProviderSessionSink;
use crate::host_output::{HostOutputDiagnostic, Journal};
use gr_realization_api::{
    ForceFeedbackEffect, ForceFeedbackEvent, ProviderError, ProviderFrame, RawReverseEvent,
    RumbleEffect,
};
use std::collections::VecDeque;

const EFFECTS: usize = 64;
const EVENTS: usize = 32;
const RETRIES: u8 = 8;
const EINVAL: i32 = -22;
const EOPNOTSUPP: i32 = -95;

pub(super) struct Feedback {
    pub(crate) playback: crate::retained::NativePlayback,
    effects: [Option<RumbleEffect>; EFFECTS],
    events: VecDeque<RawReverseEvent>,
    pending: Option<(ProviderFrame, ForceFeedbackEvent)>,
    retries: u8,
}
impl Default for Feedback {
    fn default() -> Self {
        Self {
            playback: crate::retained::NativePlayback::default(),
            effects: [None; EFFECTS],
            events: VecDeque::new(),
            pending: None,
            retries: 0,
        }
    }
}
impl Feedback {
    pub(super) fn pending(&self) -> bool {
        self.pending.is_some() || !self.events.is_empty()
    }
    pub(super) fn clear(&mut self) {
        let playback = self.playback;
        *self = Self {
            playback,
            ..Self::default()
        };
    }
    pub(super) fn service<C: Clone>(
        &mut self,
        sink: &mut ProviderSessionSink,
        retry_replies: bool,
        journal: Option<&Journal<C>>,
        callback: &mut dyn FnMut(RawReverseEvent),
    ) -> Result<(), ProviderError> {
        let result = self.service_inner(sink, retry_replies, journal, callback);
        if result.is_err() {
            self.clear();
            sink.close();
        }
        result
    }
    fn service_inner<C: Clone>(
        &mut self,
        sink: &mut ProviderSessionSink,
        retry_replies: bool,
        journal: Option<&Journal<C>>,
        callback: &mut dyn FnMut(RawReverseEvent),
    ) -> Result<(), ProviderError> {
        if !self.flush(sink, retry_replies, journal, callback)? {
            return Ok(());
        }
        if self.events.is_empty() {
            let mut overflow = false;
            sink.drain(&mut |event| {
                if self.events.len() == EVENTS {
                    overflow = true;
                } else {
                    self.events.push_back(event);
                }
            })?;
            if overflow {
                return Err(ProviderError::Read {
                    reason: "evdev reverse batch exceeds bounded ownership".into(),
                });
            }
        }
        while let Some(event) = self.events.pop_front() {
            match event {
                RawReverseEvent::ForceFeedbackUpload { request_id, effect } => {
                    let status = match effect {
                        ForceFeedbackEffect::Rumble(rumble) => {
                            if usize::try_from(rumble.id).map_or(true, |id| id >= EFFECTS) {
                                EINVAL
                            } else if rumble.trigger_button != 0 || rumble.trigger_interval_ms != 0
                            {
                                EOPNOTSUPP
                            } else {
                                0
                            }
                        }
                        ForceFeedbackEffect::Unsupported { .. } => EOPNOTSUPP,
                    };
                    self.pending = Some((
                        ProviderFrame::ForceFeedbackUploadReply { request_id, status },
                        ForceFeedbackEvent::Uploaded {
                            request_id,
                            effect,
                            status,
                        },
                    ));
                }
                RawReverseEvent::ForceFeedbackErase {
                    request_id,
                    effect_id,
                } => {
                    let present = usize::try_from(effect_id)
                        .ok()
                        .and_then(|id| self.effects.get(id))
                        .is_some_and(Option::is_some);
                    let status = if present { 0 } else { EINVAL };
                    self.pending = Some((
                        ProviderFrame::ForceFeedbackEraseReply { request_id, status },
                        ForceFeedbackEvent::Erased {
                            request_id,
                            effect_id,
                            status,
                        },
                    ));
                }
                RawReverseEvent::Evdev(events) => {
                    for event in &events {
                        self.play(*event, journal, callback)?;
                    }
                    callback(RawReverseEvent::Evdev(events));
                }
                event => callback(event),
            }
            if !self.flush(sink, retry_replies, journal, callback)? {
                return Ok(());
            }
        }
        Ok(())
    }
    fn play<C: Clone>(
        &mut self,
        event: gr_realization_api::EvdevEvent,
        journal: Option<&Journal<C>>,
        callback: &mut dyn FnMut(RawReverseEvent),
    ) -> Result<(), ProviderError> {
        if event.event_type != super::EV_FF {
            return Ok(());
        }
        let Some((effect, repetitions)) = self
            .effects
            .get(usize::from(event.code))
            .and_then(|effect| *effect)
            .zip(u32::try_from(event.value).ok())
        else {
            if let Some(journal) = journal {
                journal.diagnostic(HostOutputDiagnostic::ForceFeedbackInvalidPlayback {
                    effect_id: event.code,
                    value: event.value,
                });
            }
            return Ok(());
        };
        let latest = crate::retained::RumblePlayback {
            strong: if repetitions == 0 { 0 } else { effect.strong },
            weak: if repetitions == 0 { 0 } else { effect.weak },
            repetitions,
        };
        if self.playback.latest != Some(latest) {
            self.playback.revision =
                self.playback
                    .revision
                    .checked_add(1)
                    .ok_or_else(|| ProviderError::Read {
                        reason: "retained output revision exhausted".into(),
                    })?;
            self.playback.latest = Some(latest);
        }
        let observation = ForceFeedbackEvent::Playback {
            effect,
            repetitions,
        };
        if let Some(journal) = journal {
            journal.feedback(observation, self.playback.revision);
        }
        callback(RawReverseEvent::ForceFeedback(observation));
        Ok(())
    }

    fn flush<C: Clone>(
        &mut self,
        sink: &mut ProviderSessionSink,
        retry_replies: bool,
        journal: Option<&Journal<C>>,
        callback: &mut dyn FnMut(RawReverseEvent),
    ) -> Result<bool, ProviderError> {
        let Some((reply, observation)) = &self.pending else {
            return Ok(true);
        };
        match sink.reply(reply.clone()) {
            Ok(()) => {}
            Err(ProviderError::WouldBlock) if !retry_replies => {
                return Err(ProviderError::Write {
                    reason: "evdev completion blocked and the session must close".into(),
                });
            }
            Err(ProviderError::WouldBlock) if self.retries < RETRIES => {
                self.retries += 1;
                return Ok(false);
            }
            Err(ProviderError::WouldBlock) => {
                return Err(ProviderError::Write {
                    reason: "evdev completion retry budget exhausted".into(),
                });
            }
            Err(error) => return Err(error),
        }
        let observation = *observation;
        match observation {
            ForceFeedbackEvent::Uploaded {
                effect: ForceFeedbackEffect::Rumble(effect),
                status: 0,
                ..
            } => {
                self.effects[usize::try_from(effect.id).expect("validated effect id")] =
                    Some(effect);
            }
            ForceFeedbackEvent::Erased {
                effect_id,
                status: 0,
                ..
            } => {
                self.effects[usize::try_from(effect_id).expect("validated effect id")] = None;
            }
            _ => {}
        }
        self.pending = None;
        self.retries = 0;
        if let Some(journal) = journal {
            journal.feedback(observation, self.playback.revision);
        }
        callback(RawReverseEvent::ForceFeedback(observation));
        Ok(true)
    }
}
