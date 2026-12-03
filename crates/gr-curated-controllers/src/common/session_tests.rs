use super::*;
use crate::{
    dualsense::DualSenseDefinition, dualshock4::DualShock4Definition,
    switch_pro::SwitchProDefinition, xbox360::Xbox360Definition,
};
use gr_hid::{Limits, Runtime};
use gr_provider_linux_uhid::HidTransport;
use gr_realization_api::{
    EventReadiness, ProviderDiagnostics, ProviderReverseEventSink, ProviderState,
    RealizationSessionId,
};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

pub(crate) trait InputFixture: Clone {
    type Inputs: Clone;
    fn test_inputs(&self) -> &Self::Inputs;
    fn test_inputs_mut(&mut self) -> &mut Self::Inputs;
    fn test_into_inputs(self) -> Self::Inputs;
}
pub(crate) trait ControllerFixture {
    type State: InputFixture;
    fn test_state(&self) -> &Self::State;
}
macro_rules! input_fixture {
    ($($state:ty),* $(,)?) => {$(
        impl InputFixture for $state {
            type Inputs = Self;
            fn test_inputs(&self) -> &Self { self }
            fn test_inputs_mut(&mut self) -> &mut Self { self }
            fn test_into_inputs(self) -> Self { self }
        }
    )*};
}
input_fixture!(
    crate::DualSenseInputs,
    crate::DualShock4Inputs,
    crate::SwitchProInputs,
    crate::Xbox360Inputs,
    crate::wii_remote::WiiRemoteInputs,
    crate::steam_controller_2026::SteamController2026Inputs,
    crate::xbox_series::XboxSeriesInputs,
);
impl ControllerFixture for crate::steam_controller_2026::SteamController2026Controller {
    type State = crate::steam_controller_2026::SteamController2026Inputs;
    fn test_state(&self) -> &Self::State {
        self.inputs()
    }
}

impl ControllerFixture for crate::xbox_series::XboxSeriesController {
    type State = crate::xbox_series::XboxSeriesInputs;
    fn test_state(&self) -> &Self::State {
        self.inputs()
    }
}

#[derive(Default)]
struct WorkerRecord<S> {
    attempts: Vec<S>,
    fail_once: bool,
    fail_output: bool,
    lost_outputs: u64,
    outputs: VecDeque<RawReverseEvent>,
    closes: usize,
}
struct FakeWorker<S>(Arc<Mutex<WorkerRecord<S>>>);
impl<S: Clone + Send> super::WorkerBridge<S> for FakeWorker<S> {
    fn update(&mut self, state: &S) -> Result<(), ProviderError> {
        let mut record = self.0.lock().unwrap();
        record.attempts.push(state.clone());
        if std::mem::take(&mut record.fail_once) {
            Err(ProviderError::WouldBlock)
        } else {
            Ok(())
        }
    }
    fn output(&mut self) -> Result<Option<RawReverseEvent>, ProviderError> {
        let mut record = self.0.lock().unwrap();
        if record.fail_output {
            Err(ProviderError::Read {
                reason: "synthetic worker death".into(),
            })
        } else {
            Ok(record.outputs.pop_front())
        }
    }
    fn diagnostics(&mut self) -> ProviderDiagnostics {
        ProviderDiagnostics {
            state: if self.0.lock().unwrap().closes == 0 {
                ProviderState::Open
            } else {
                ProviderState::Closed
            },
            frames_sent: 0,
            reverse_events_drained: 0,
            write_failures: 0,
            lifecycle_events: 0,
            dropped_writes: 0,
            last_dropped_write: None,
            last_error: None,
        }
    }
    fn dropped_output_events(&self) -> u64 {
        self.0.lock().unwrap().lost_outputs
    }
    fn close(&mut self) -> Result<(), ProviderError> {
        self.0.lock().unwrap().closes += 1;
        Ok(())
    }
}

#[test]
fn usb_worker_service_drains_reverse_output_and_failure_terminates_once() {
    let record = Arc::new(Mutex::new(WorkerRecord {
        outputs: VecDeque::from([RawReverseEvent::HidOutput {
            report_id: Some(5),
            bytes: vec![1, 2],
        }]),
        ..WorkerRecord::default()
    }));
    let mut controller = crate::create_dualsense_usb_worker(Box::new(FakeWorker(record.clone())));
    let mut seen = 0;
    controller.service(&mut |_| seen += 1).unwrap();
    assert_eq!(seen, 1);
    record.lock().unwrap().fail_output = true;
    assert!(controller.service(&mut |_| {}).is_err());
    assert!(matches!(
        controller.set_native(crate::DualSenseControl::Cross, true),
        Err(ControlError::Closed)
    ));
    controller.close();
    assert_eq!(record.lock().unwrap().closes, 1);
}

#[test]
fn usb_worker_retries_one_accepted_snapshot_and_closes_once() {
    let record = Arc::new(Mutex::new(WorkerRecord {
        fail_once: true,
        ..WorkerRecord::default()
    }));
    let mut controller = crate::create_dualsense_usb_worker(Box::new(FakeWorker(record.clone())));
    controller
        .set_native(crate::DualSenseControl::Cross, true)
        .unwrap();
    assert!(controller.is_dirty());
    assert!(controller.commit().is_err());
    assert!(controller.is_dirty());
    controller.commit().unwrap();
    assert!(!controller.is_dirty());
    controller.commit().unwrap();
    controller.close();
    controller.close();
    let record = record.lock().unwrap();
    assert_eq!(record.attempts.len(), 2);
    assert_eq!(record.attempts[0], record.attempts[1]);
    assert_eq!(record.closes, 1);
}

#[derive(Default)]
pub(crate) struct Record {
    pub(crate) events: VecDeque<RawReverseEvent>,
    pub(crate) sent: Vec<ProviderFrame>,
    pub(crate) attempts: Vec<ProviderFrame>,
    pub(crate) fail: VecDeque<ProviderError>,
    closed: bool,
    pub(crate) destroys: usize,
    burst: usize,
    read_error: Option<ProviderError>,
}
pub(crate) struct Fake(pub(crate) Arc<Mutex<Record>>);
impl NativeProviderSession for Fake {
    fn send(&mut self, frame: ProviderFrame) -> Result<(), ProviderError> {
        let mut r = self.0.lock().unwrap();
        if r.closed {
            return Err(ProviderError::Closed);
        }
        r.attempts.push(frame.clone());
        if let Some(e) = r.fail.pop_front() {
            return Err(e);
        }
        r.sent.push(frame);
        Ok(())
    }
    fn drain_reverse_events(
        &mut self,
        out: &mut dyn ProviderReverseEventSink,
    ) -> Result<(), ProviderError> {
        let mut r = self.0.lock().unwrap();
        if r.closed {
            return Err(ProviderError::Closed);
        }
        let event = r.events.pop_front().ok_or(ProviderError::WouldBlock)?;
        out.push(ProviderReverseEvent {
            session: RealizationSessionId(7),
            sequence: 1,
            event,
        });
        for _ in 1..r.burst {
            if let Some(event) = r.events.pop_front() {
                out.push(ProviderReverseEvent {
                    session: RealizationSessionId(7),
                    sequence: 1,
                    event,
                });
            }
        }
        if let Some(error) = r.read_error.take() {
            return Err(error);
        }
        Ok(())
    }
    fn readiness(&self) -> EventReadiness {
        EventReadiness::AlwaysPoll
    }
    fn diagnostics(&self) -> ProviderDiagnostics {
        ProviderDiagnostics {
            state: ProviderState::Open,
            frames_sent: 0,
            reverse_events_drained: 0,
            write_failures: 0,
            lifecycle_events: 0,
            dropped_writes: 0,
            last_dropped_write: None,
            last_error: None,
        }
    }
    fn close(&mut self) -> Result<(), ProviderError> {
        let mut r = self.0.lock().unwrap();
        if !r.closed {
            r.closed = true;
            r.destroys += 1;
        }
        Ok(())
    }
}
fn rig<D: HidDriver>(
    driver: &D,
    numbered: [bool; 3],
) -> (Runtime<D::Hid, HidTransport>, Arc<Mutex<Record>>) {
    rig_with_address(
        driver,
        numbered,
        [2, 1, 2, 3, 4, 5],
        RealizationTarget::LINUX_UHID_USB,
    )
}
fn rig_with_address<D: HidDriver>(
    driver: &D,
    numbered: [bool; 3],
    identity: [u8; 6],
    target: RealizationTarget,
) -> (Runtime<D::Hid, HidTransport>, Arc<Mutex<Record>>) {
    let record = Arc::new(Mutex::new(Record::default()));
    let io = HidTransport::from_session(
        Box::new(Fake(record.clone())),
        RealizationSessionId(7),
        numbered,
    );
    (
        Runtime::new(
            driver.hid_protocol_for_target(RealizationSessionId(7), identity, target),
            io,
            7,
            Limits::default(),
        )
        .unwrap(),
        record,
    )
}
fn probes<D: HidDriver>(driver: &D, numbered: [bool; 3], features: &[(u8, usize)]) {
    let (mut rt, io) = rig(driver, numbered);
    rt.service(0).unwrap();
    for &(id, len) in features {
        for report_type in [0, 1, 2, 99] {
            io.lock()
                .unwrap()
                .events
                .push_back(RawReverseEvent::HidGetReportRequest {
                    request_id: 44,
                    report_id: id,
                    report_type,
                });
            rt.service(1).unwrap();
            let record = io.lock().unwrap();
            let Some(ProviderFrame::HidGetReportReply {
                request_id,
                status,
                bytes,
            }) = record.sent.last()
            else {
                panic!("missing GET completion");
            };
            assert_eq!(*request_id, 44);
            assert_eq!(*status, if report_type == 0 { 0 } else { -95 });
            assert_eq!(bytes.len(), if report_type == 0 { len } else { 0 });
        }
    }
    for (report_type, is_numbered) in [
        (0, numbered[2]),
        (1, numbered[1]),
        (2, numbered[0]),
        (99, false),
    ] {
        let id = if is_numbered { 255 } else { 0 };
        io.lock()
            .unwrap()
            .events
            .push_back(RawReverseEvent::HidSetReportRequest {
                request_id: 44,
                report_id: id,
                report_type,
                bytes: if is_numbered { vec![id] } else { vec![] },
            });
        rt.service(2).unwrap();
        assert!(matches!(
            io.lock().unwrap().sent.last(),
            Some(ProviderFrame::HidSetReportReply {
                request_id: 44,
                status: -95
            })
        ));
    }
    rt.close().unwrap();
    rt.close().unwrap();
    drop(rt);
    assert_eq!(io.lock().unwrap().destroys, 1);
}
/// The mock transport sees synthetic reports, not a host or physical device.
fn synthetic_feature<D: HidDriver>(
    driver: &D,
    identity: [u8; 6],
    report_id: u8,
    expected_length: usize,
) -> Vec<u8> {
    let (mut runtime, io) = rig_with_address(
        driver,
        [true; 3],
        identity,
        RealizationTarget::LINUX_UHID_USB,
    );
    runtime.service(0).unwrap();
    io.lock()
        .unwrap()
        .events
        .push_back(RawReverseEvent::HidGetReportRequest {
            request_id: 31,
            report_id,
            report_type: 0,
        });
    runtime.service(1).unwrap();
    let report = {
        let record = io.lock().unwrap();
        let Some(ProviderFrame::HidGetReportReply {
            request_id: 31,
            status: 0,
            bytes,
        }) = record.sent.last()
        else {
            panic!("expected successful synthetic feature response");
        };
        assert_eq!(bytes.len(), expected_length);
        bytes.clone()
    };
    runtime.close().unwrap();
    assert_eq!(io.lock().unwrap().destroys, 1);
    report
}

#[test]
fn sony_synthetic_identity_changes_but_constant_factory_features_do_not() {
    // Synthetic, generated locally: no captured pairing or calibration data.
    let first = test_address(201);
    let second = test_address(202);
    assert_ne!(
        synthetic_feature(&DualSenseDefinition::default(), first, 0x09, 20),
        synthetic_feature(&DualSenseDefinition::default(), second, 0x09, 20)
    );
    for (id, size) in [(0x05, 41), (0x20, 64)] {
        assert_eq!(
            synthetic_feature(&DualSenseDefinition::default(), first, id, size),
            synthetic_feature(&DualSenseDefinition::default(), second, id, size)
        );
    }
    assert_ne!(
        synthetic_feature(&DualShock4Definition::default(), first, 0x12, 16),
        synthetic_feature(&DualShock4Definition::default(), second, 0x12, 16)
    );
    for (id, size) in [(0x02, 37), (0xa3, 49)] {
        assert_eq!(
            synthetic_feature(&DualShock4Definition::default(), first, id, size),
            synthetic_feature(&DualShock4Definition::default(), second, id, size)
        );
    }
}

#[test]
fn every_family_owns_exact_feature_and_set_completion_with_reused_kernel_ids() {
    probes(
        &DualSenseDefinition::default(),
        [true; 3],
        &[(5, 41), (9, 20), (32, 64)],
    );
    probes(
        &DualShock4Definition::default(),
        [true; 3],
        &[(2, 37), (18, 16), (163, 49)],
    );
    probes(&SwitchProDefinition::default(), [true, true, false], &[]);
    probes(&Xbox360Definition, [false; 3], &[]);
}
#[test]
fn dualsense_validates_set_before_ack_and_keeps_retry_identity() {
    let (mut rt, io) = rig(&DualSenseDefinition::default(), [true; 3]);
    rt.service(0).unwrap();
    io.lock()
        .unwrap()
        .events
        .push_back(RawReverseEvent::HidSetReportRequest {
            request_id: 8,
            report_id: 2,
            report_type: 1,
            bytes: vec![2],
        });
    rt.service(1).unwrap();
    assert!(matches!(
        io.lock().unwrap().sent.last(),
        Some(ProviderFrame::HidSetReportReply {
            request_id: 8,
            status: -22
        })
    ));
    let mut valid = vec![0; 48];
    valid[0] = 2;
    io.lock()
        .unwrap()
        .events
        .push_back(RawReverseEvent::HidSetReportRequest {
            request_id: 8,
            report_id: 2,
            report_type: 1,
            bytes: valid,
        });
    io.lock().unwrap().fail.push_back(ProviderError::WouldBlock);
    let outputs = rt.service(2).unwrap();
    assert_eq!(outputs.len(), 1);
    assert!(rt.wants_write());
    rt.service(3).unwrap();
    assert!(!rt.wants_write());
    let r = io.lock().unwrap();
    assert_eq!(
        r.attempts[r.attempts.len() - 1],
        r.attempts[r.attempts.len() - 2]
    );
    assert!(matches!(
        r.sent.last(),
        Some(ProviderFrame::HidSetReportReply {
            request_id: 8,
            status: 0
        })
    ));
}
#[test]
fn switch_handshake_runs_without_callbacks_or_semantic_commits() {
    let (mut rt, io) = rig(&SwitchProDefinition::default(), [true, true, false]);
    rt.service(0).unwrap();
    io.lock()
        .unwrap()
        .events
        .push_back(RawReverseEvent::HidOutput {
            report_id: Some(0x80),
            bytes: vec![1],
        });
    rt.service(1).unwrap();
    assert!(
        io.lock().unwrap().sent.iter().any(
            |f| matches!(f,ProviderFrame::HidInput {report_id:Some(0x81),bytes} if bytes[0]==1)
        )
    );
    let mut payload = vec![0; 63];
    payload[9] = 3;
    payload[10] = 0x30;
    io.lock()
        .unwrap()
        .events
        .push_back(RawReverseEvent::HidOutput {
            report_id: Some(1),
            bytes: payload,
        });
    rt.service(2).unwrap();
    assert!(rt.protocol().stream_enabled);
    let count = io.lock().unwrap().sent.len();
    rt.service(4002).unwrap();
    assert_eq!(io.lock().unwrap().sent.len(), count + 1);
    assert!(
        io.lock().unwrap().sent.iter().any(
            |f| matches!(f,ProviderFrame::HidInput {report_id:Some(0x21),bytes} if bytes[13]==3)
        )
    );
}
#[test]
fn switch_restored_identity_is_shared_by_both_host_probe_replies() {
    use crate::switch_pro::SwitchProIdentity;
    let identity = SwitchProIdentity::from_bytes(super::test_address(1)).unwrap();
    let distinct = SwitchProIdentity::from_bytes(super::test_address(2)).unwrap();
    assert_ne!(identity, distinct);
    assert_eq!(
        SwitchProIdentity::from_bytes(identity.bytes()).unwrap(),
        identity
    );
    for identity in [identity, distinct, identity] {
        let (mut runtime, io) = rig_with_address(
            &SwitchProDefinition::default(),
            [true, true, false],
            identity.bytes(),
            RealizationTarget::LINUX_UHID_USB,
        );
        let mut subcommand = vec![0; 63];
        subcommand[9] = 2;
        io.lock().unwrap().events.extend([
            RawReverseEvent::HidOutput {
                report_id: Some(0x80),
                bytes: vec![1],
            },
            RawReverseEvent::HidOutput {
                report_id: Some(1),
                bytes: subcommand,
            },
        ]);
        for now in 0..4 {
            runtime.service(now).unwrap();
        }
        let mut status_address = identity.bytes();
        status_address.reverse();
        let record = io.lock().unwrap();
        assert!(record.events.is_empty());
        assert!(record.sent.iter().any(|frame| matches!(frame,
            ProviderFrame::HidInput { report_id: Some(0x81), bytes }
                if bytes[0] == 1 && bytes[3..9] == status_address)));
        assert!(record.sent.iter().any(|frame| matches!(frame,
            ProviderFrame::HidInput { report_id: Some(0x21), bytes }
                if bytes[12..14] == [0x82, 0x02] && bytes[18..24] == identity.bytes())));
        drop(record);
        runtime.close().unwrap();
        runtime.close().unwrap();
        assert_eq!(io.lock().unwrap().destroys, 1);
    }
}

#[test]
fn stop_cancels_unsent_input_start_resumes_and_consumer_close_is_not_terminal() {
    let (mut rt, io) = rig(&DualSenseDefinition::default(), [true; 3]);
    io.lock().unwrap().fail.push_back(ProviderError::WouldBlock);
    rt.service(0).unwrap();
    io.lock()
        .unwrap()
        .events
        .push_back(RawReverseEvent::HidLifecycle(gr_hid::Lifecycle::Stop));
    rt.service(1).unwrap();
    assert!(io.lock().unwrap().sent.is_empty());
    assert_eq!(rt.deadline(), None);
    io.lock()
        .unwrap()
        .events
        .push_back(RawReverseEvent::HidLifecycle(gr_hid::Lifecycle::Start {
            numbered_input: true,
            numbered_output: true,
            numbered_feature: true,
        }));
    rt.service(2).unwrap();
    assert_eq!(io.lock().unwrap().sent.len(), 1);
    io.lock()
        .unwrap()
        .events
        .push_back(RawReverseEvent::HidLifecycle(gr_hid::Lifecycle::Close));
    rt.service(3).unwrap();
    assert!(!rt.is_closed());
}
#[test]
fn malformed_set_completes_or_closes_in_its_consuming_cycle() {
    for blocked in [false, true] {
        let (mut rt, io) = rig(&DualSenseDefinition::default(), [true; 3]);
        rt.service(0).unwrap();
        io.lock()
            .unwrap()
            .events
            .push_back(RawReverseEvent::HidSetReportRequest {
                request_id: 12,
                report_id: 2,
                report_type: 1,
                bytes: vec![],
            });
        if blocked {
            io.lock().unwrap().fail.push_back(ProviderError::WouldBlock);
        }
        let result = rt.service(1);
        assert_eq!(result.is_err(), blocked);
        if blocked {
            assert!(rt.is_closed());
            assert_eq!(io.lock().unwrap().destroys, 1);
        } else {
            assert!(matches!(
                io.lock().unwrap().sent.last(),
                Some(ProviderFrame::HidSetReportReply {
                    request_id: 12,
                    status: -22
                })
            ));
        }
    }
}

fn evdev_rig<D: HidDriver>(driver: D) -> (ControllerSession<D>, Arc<Mutex<Record>>) {
    let prepared = prepare_realization(&driver, RealizationTarget::LINUX_UINPUT).unwrap();
    assert!(
        prepared
            .entry()
            .provider_requirements
            .requires_reverse_output
    );
    let record = Arc::new(Mutex::new(Record::default()));
    let runtime = ControllerRuntime::new(
        driver,
        ProviderSessionSink {
            session: Box::new(Fake(record.clone())),
            closed: false,
            close_error: None,
            fatal_write: false,
        },
        prepared,
    )
    .unwrap();
    let journal = ControllerSession::<D>::native_journal(RealizationTarget::LINUX_UINPUT).unwrap();
    (ControllerSession::native(runtime, journal), record)
}
fn rumble(id: i16) -> gr_realization_api::ForceFeedbackEffect {
    gr_realization_api::ForceFeedbackEffect::Rumble(gr_realization_api::RumbleEffect {
        id,
        strong: 1234,
        weak: 5678,
        length_ms: 321,
        delay_ms: 17,
        trigger_button: 0,
        trigger_interval_ms: 0,
    })
}
fn evdev_poll<D: HidDriver>(
    session: &mut ControllerSession<D>,
    record: &Arc<Mutex<Record>>,
    event: RawReverseEvent,
) -> Vec<RawReverseEvent> {
    record.lock().unwrap().events.push_back(event);
    let mut observations = Vec::new();
    session
        .drain(&mut |event| observations.push(event))
        .unwrap();
    observations
}
fn feedback_cycle<D: HidDriver>(driver: D) {
    use gr_realization_api::{EvdevEvent, ForceFeedbackEvent};
    let (mut session, record) = evdev_rig(driver);
    let effect = rumble(3);
    let observation = evdev_poll(
        &mut session,
        &record,
        RawReverseEvent::ForceFeedbackUpload {
            request_id: 99,
            effect,
        },
    );
    assert_eq!(
        record.lock().unwrap().sent,
        vec![ProviderFrame::ForceFeedbackUploadReply {
            request_id: 99,
            status: 0,
        }]
    );
    assert_eq!(
        observation,
        vec![RawReverseEvent::ForceFeedback(
            ForceFeedbackEvent::Uploaded {
                request_id: 99,
                effect,
                status: 0,
            }
        )]
    );
    let play = |value| {
        RawReverseEvent::Evdev(vec![EvdevEvent {
            event_type: EV_FF,
            code: 3,
            value,
        }])
    };
    // Explicit stop followed by the kernel erase stop are both valid commands.
    for repetitions in [2, 0, 0] {
        let observation = evdev_poll(&mut session, &record, play(repetitions));
        assert!(
            matches!(&observation[0], RawReverseEvent::ForceFeedback(ForceFeedbackEvent::Playback {
            effect, repetitions: count,
        }) if effect.strong == 1234 && effect.weak == 5678 && effect.length_ms == 321
            && effect.delay_ms == 17 && *count == u32::try_from(repetitions).unwrap())
        );
    }
    evdev_poll(
        &mut session,
        &record,
        RawReverseEvent::ForceFeedbackErase {
            request_id: 99,
            effect_id: 3,
        },
    );
    assert_eq!(
        record.lock().unwrap().sent.last(),
        Some(&ProviderFrame::ForceFeedbackEraseReply {
            request_id: 99,
            status: 0
        })
    );
    assert_eq!(evdev_poll(&mut session, &record, play(1)), vec![play(1)]);
    for _ in 0..10 {
        session
            .drain(&mut |_| panic!("duplicate observation"))
            .unwrap();
    }
    assert_eq!(record.lock().unwrap().sent.len(), 2);
    session.close();
    session.close();
    assert!(matches!(
        session.drain(&mut |_| panic!("closed callback")),
        Err(ProviderError::Closed)
    ));
    assert!(session.commit().is_err());
    drop(session);
    assert_eq!(record.lock().unwrap().destroys, 1);
}
#[test]
fn all_families_complete_evdev_upload_play_stop_erase_in_consuming_poll() {
    feedback_cycle(DualSenseDefinition::default());
    feedback_cycle(DualShock4Definition::default());
    feedback_cycle(SwitchProDefinition::default());
    feedback_cycle(Xbox360Definition);
}
#[test]
fn evdev_rejects_unsupported_effects_and_invalid_ids_with_exact_errors() {
    use gr_realization_api::ForceFeedbackEffect;
    let (mut session, record) = evdev_rig(DualShock4Definition::default());
    let ForceFeedbackEffect::Rumble(mut triggered) = rumble(0) else {
        unreachable!()
    };
    triggered.trigger_button = 1;
    for (effect, status) in [
        (ForceFeedbackEffect::Unsupported { id: 0, kind: 0x51 }, -95),
        (rumble(-1), -22),
        (rumble(64), -22),
        (ForceFeedbackEffect::Rumble(triggered), -95),
    ] {
        evdev_poll(
            &mut session,
            &record,
            RawReverseEvent::ForceFeedbackUpload {
                request_id: 7,
                effect,
            },
        );
        assert_eq!(
            record.lock().unwrap().sent.last(),
            Some(&ProviderFrame::ForceFeedbackUploadReply {
                request_id: 7,
                status
            })
        );
    }
    for effect_id in [0, 64, u32::MAX] {
        evdev_poll(
            &mut session,
            &record,
            RawReverseEvent::ForceFeedbackErase {
                request_id: 7,
                effect_id,
            },
        );
        assert_eq!(
            record.lock().unwrap().sent.last(),
            Some(&ProviderFrame::ForceFeedbackEraseReply {
                request_id: 7,
                status: -22
            })
        );
    }
}
#[test]
fn evdev_unsent_reply_is_owned_retried_and_observed_exactly_once() {
    let (mut session, record) = evdev_rig(SwitchProDefinition::default());
    record
        .lock()
        .unwrap()
        .fail
        .push_back(ProviderError::WouldBlock);
    assert!(
        evdev_poll(
            &mut session,
            &record,
            RawReverseEvent::ForceFeedbackUpload {
                request_id: 42,
                effect: rumble(0)
            }
        )
        .is_empty()
    );
    assert!(session.wants_write());
    assert_eq!(session.next_service_in(), Some(std::time::Duration::ZERO));
    let mut seen = Vec::new();
    session.drain(&mut |event| seen.push(event)).unwrap();
    assert_eq!(seen.len(), 1);
    assert!(!session.wants_write());
    let r = record.lock().unwrap();
    assert_eq!(r.attempts.len(), 2);
    assert_eq!(r.attempts[0], r.attempts[1]);
    assert_eq!(r.sent.len(), 1);
}
#[test]
fn evdev_uncertain_completion_and_exhausted_retries_close_terminally() {
    for error in [
        ProviderError::Write {
            reason: "uncertain ioctl".into(),
        },
        ProviderError::WouldBlock,
    ] {
        let (mut session, record) = evdev_rig(DualShock4Definition::default());
        record
            .lock()
            .unwrap()
            .events
            .push_back(RawReverseEvent::ForceFeedbackUpload {
                request_id: 1,
                effect: rumble(0),
            });
        for _ in 0..9 {
            record.lock().unwrap().fail.push_back(error.clone());
        }
        let mut failed = false;
        for _ in 0..9 {
            if session
                .drain(&mut |_| panic!("unconfirmed completion"))
                .is_err()
            {
                failed = true;
                break;
            }
        }
        assert!(failed);
        assert!(!session.wants_write());
        assert_eq!(session.readiness(), None);
        assert_eq!(session.next_service_in(), None);
        assert!(session.update_state(|_| Ok(())).is_err());
        session.close();
        session.close();
        drop(session);
        assert_eq!(record.lock().unwrap().destroys, 1);
    }
}
#[test]
fn evdev_effect_ownership_is_independent_across_same_application_ids() {
    let (mut first, one) = evdev_rig(DualShock4Definition::default());
    let (mut second, two) = evdev_rig(DualShock4Definition::default());
    evdev_poll(
        &mut first,
        &one,
        RawReverseEvent::ForceFeedbackUpload {
            request_id: 1,
            effect: rumble(0),
        },
    );
    evdev_poll(
        &mut second,
        &two,
        RawReverseEvent::ForceFeedbackUpload {
            request_id: 1,
            effect: rumble(0),
        },
    );
    first.close();
    evdev_poll(
        &mut second,
        &two,
        RawReverseEvent::ForceFeedbackErase {
            request_id: 1,
            effect_id: 0,
        },
    );
    assert_eq!(
        two.lock().unwrap().sent.last(),
        Some(&ProviderFrame::ForceFeedbackEraseReply {
            request_id: 1,
            status: 0
        })
    );
    assert_eq!(one.lock().unwrap().destroys, 1);
    assert_eq!(two.lock().unwrap().destroys, 0);
}

#[test]
fn evdev_overflow_and_partial_read_failure_cancel_owned_requests() {
    for overflow in [false, true] {
        let (mut session, record) = evdev_rig(SwitchProDefinition::default());
        {
            let mut r = record.lock().unwrap();
            r.burst = 33;
            if !overflow {
                r.read_error = Some(ProviderError::Read {
                    reason: "removed after begin".into(),
                });
            }
            for request_id in 0..if overflow { 33 } else { 1 } {
                r.events.push_back(RawReverseEvent::ForceFeedbackUpload {
                    request_id,
                    effect: rumble(0),
                });
            }
        }
        assert!(
            session
                .drain(&mut |_| panic!("unconfirmed completion"))
                .is_err()
        );
        assert!(!session.wants_write());
        session.close();
        let r = record.lock().unwrap();
        assert_eq!(r.destroys, 1);
        assert!(r.sent.is_empty());
    }
}
#[test]
fn evdev_effect_table_accepts_all_slots_and_updates_without_growing() {
    let (mut session, record) = evdev_rig(DualShock4Definition::default());
    for id in 0..64 {
        evdev_poll(
            &mut session,
            &record,
            RawReverseEvent::ForceFeedbackUpload {
                request_id: 0,
                effect: rumble(id),
            },
        );
        assert_eq!(
            record.lock().unwrap().sent.last(),
            Some(&ProviderFrame::ForceFeedbackUploadReply {
                request_id: 0,
                status: 0
            })
        );
    }
    for _ in 0..100 {
        evdev_poll(
            &mut session,
            &record,
            RawReverseEvent::ForceFeedbackUpload {
                request_id: 0,
                effect: rumble(63),
            },
        );
    }
    for effect_id in 0..64 {
        evdev_poll(
            &mut session,
            &record,
            RawReverseEvent::ForceFeedbackErase {
                request_id: 0,
                effect_id,
            },
        );
        assert_eq!(
            record.lock().unwrap().sent.last(),
            Some(&ProviderFrame::ForceFeedbackEraseReply {
                request_id: 0,
                status: 0
            })
        );
    }
}
#[test]
fn closing_an_unsent_evdev_completion_cannot_resurrect_it() {
    let (mut session, record) = evdev_rig(Xbox360Definition);
    record
        .lock()
        .unwrap()
        .fail
        .push_back(ProviderError::WouldBlock);
    evdev_poll(
        &mut session,
        &record,
        RawReverseEvent::ForceFeedbackUpload {
            request_id: 8,
            effect: rumble(0),
        },
    );
    session.close();
    session.close();
    assert!(!session.wants_write());
    assert!(
        session
            .drain(&mut |_| panic!("closed observation"))
            .is_err()
    );
    assert_eq!(record.lock().unwrap().attempts.len(), 1);
    assert_eq!(record.lock().unwrap().destroys, 1);
}

fn evdev_face_positions<D: HidDriver>(driver: &D, west: u16, north: u16) {
    use gr_controller_contract::{DigitalControlUpdate, FaceButton};
    let selection = gr_realization_api::RealizationSelection {
        controller: driver.controller_id(),
        target: RealizationTarget::LINUX_UINPUT,
    };
    for (button, code) in [
        (FaceButton::South, 304),
        (FaceButton::East, 305),
        (FaceButton::West, west),
        (FaceButton::North, north),
    ] {
        let mut state = driver.neutral_state();
        for pressed in [true, false, true, false] {
            driver
                .apply_digital(
                    &mut state,
                    DigitalControlUpdate::FaceButton { button, pressed },
                )
                .unwrap();
            let ProviderFrame::Evdev(events) = driver.encode(selection, &state).unwrap() else {
                panic!("evdev")
            };
            let active: Vec<_> = events
                .iter()
                .filter(|event| event.event_type == EV_KEY && event.value != 0)
                .map(|event| event.code)
                .collect();
            assert_eq!(active, if pressed { vec![code] } else { vec![] });
        }
    }
}
#[test]
fn every_evdev_family_preserves_individual_spatial_face_buttons() {
    evdev_face_positions(&DualSenseDefinition::default(), 308, 307);
    evdev_face_positions(&DualShock4Definition::default(), 308, 307);
    evdev_face_positions(&SwitchProDefinition::default(), 308, 307);
    // xpad retains legacy BTN_X/BTN_Y codes; SDL maps that profile accordingly.
    evdev_face_positions(&Xbox360Definition, 307, 308);
}

fn family_failure_isolation<D: HidDriver>(driver: &D, numbered: [bool; 3]) {
    for fail_read in [false, true] {
        let (first, first_io) = rig(driver, numbered);
        let (middle, middle_io) = rig(driver, numbered);
        let (last, last_io) = rig(driver, numbered);
        let mut runtimes = [first, middle, last];
        let records = [first_io, middle_io, last_io];
        for runtime in &mut runtimes {
            runtime.service(0).unwrap();
        }
        for cycle in 1..=8 {
            for index in [2, 0, 1] {
                if index == 1 && cycle > 3 {
                    continue;
                }
                records[index].lock().unwrap().events.push_back(
                    RawReverseEvent::HidSetReportRequest {
                        request_id: 44,
                        report_id: 0,
                        report_type: 99,
                        bytes: vec![],
                    },
                );
                if index == 1 && cycle == 3 && fail_read {
                    records[index].lock().unwrap().read_error = Some(ProviderError::Read {
                        reason: "injected removal during request".into(),
                    });
                    assert!(runtimes[index].service(cycle).is_err());
                    assert!(runtimes[index].is_closed());
                } else {
                    runtimes[index].service(cycle).unwrap();
                    assert_eq!(
                        records[index].lock().unwrap().sent.last(),
                        Some(&ProviderFrame::HidSetReportReply {
                            request_id: 44,
                            status: -95
                        })
                    );
                }
                if index == 1 && cycle == 3 {
                    runtimes[index].close().unwrap();
                }
            }
        }
        for (index, runtime) in runtimes.iter_mut().enumerate() {
            runtime.close().unwrap();
            runtime.close().unwrap();
            let count = records[index].lock().unwrap().attempts.len();
            records[index]
                .lock()
                .unwrap()
                .events
                .push_back(RawReverseEvent::HidLifecycle(gr_hid::Lifecycle::Open));
            assert!(runtime.service(9).is_err());
            assert_eq!(records[index].lock().unwrap().attempts.len(), count);
            assert_eq!(records[index].lock().unwrap().destroys, 1);
        }
        for index in [0, 2] {
            assert_eq!(
                records[index]
                    .lock()
                    .unwrap()
                    .sent
                    .iter()
                    .filter(|frame| matches!(
                        frame,
                        ProviderFrame::HidSetReportReply {
                            request_id: 44,
                            status: -95
                        }
                    ))
                    .count(),
                8
            );
        }
        drop(runtimes);
        for record in records {
            assert_eq!(record.lock().unwrap().destroys, 1);
        }
    }
}
#[test]
fn all_hid_families_isolate_removal_and_partial_read_failure_with_reused_ids() {
    family_failure_isolation(&DualSenseDefinition::default(), [true; 3]);
    family_failure_isolation(&DualShock4Definition::default(), [true; 3]);
    family_failure_isolation(&SwitchProDefinition::default(), [true, true, false]);
    family_failure_isolation(&Xbox360Definition, [false; 3]);
}

fn evdev_service_contract<D: HidDriver>(driver: D) {
    let (mut session, record) = evdev_rig(driver);
    {
        let mut r = record.lock().unwrap();
        r.burst = 2;
        for request_id in [41, 42] {
            r.events.push_back(RawReverseEvent::ForceFeedbackUpload {
                request_id,
                effect: rumble(0),
            });
        }
    }
    let mut observed = 0;
    session
        .drain(&mut |_| {
            // Even the first optional observer sees both required completions.
            assert_eq!(
                record.lock().unwrap().sent,
                vec![
                    ProviderFrame::ForceFeedbackUploadReply {
                        request_id: 41,
                        status: 0
                    },
                    ProviderFrame::ForceFeedbackUploadReply {
                        request_id: 42,
                        status: 0
                    },
                ]
            );
            observed += 1;
        })
        .unwrap();
    assert_eq!(observed, 2);
    session
        .drain(&mut |_| panic!("duplicate observation"))
        .unwrap();
    assert!(session.readiness().is_some());
    assert!(session.next_service_in().is_some());
    session.close();
    session.close();
    assert_eq!(session.readiness(), None);
    assert_eq!(session.next_service_in(), None);
    assert!(!session.wants_write());
    assert!(matches!(
        session.drain(&mut |_| panic!("closed observation")),
        Err(ProviderError::Closed)
    ));
    assert_eq!(record.lock().unwrap().destroys, 1);
}

#[test]
fn every_evdev_family_completes_required_batch_before_optional_observers() {
    evdev_service_contract(DualSenseDefinition::default());
    evdev_service_contract(DualShock4Definition::default());
    evdev_service_contract(SwitchProDefinition::default());
    evdev_service_contract(Xbox360Definition);
}

#[test]
fn evdev_optional_playback_observations_are_bounded_and_loss_is_visible() {
    let (mut session, record) = evdev_rig(Xbox360Definition);
    evdev_poll(
        &mut session,
        &record,
        RawReverseEvent::ForceFeedbackUpload {
            request_id: 1,
            effect: rumble(0),
        },
    );
    {
        let mut r = record.lock().unwrap();
        r.burst = 32;
        for _ in 0..32 {
            r.events.push_back(RawReverseEvent::Evdev(vec![
                gr_realization_api::EvdevEvent {
                    event_type: EV_FF,
                    code: 0,
                    value: 1,
                },
            ]));
        }
    }
    let mut seen = 0;
    session.drain(&mut |_| seen += 1).unwrap();
    assert_eq!(seen, 32);
    assert_eq!(session.dropped_observations(), 32);
    session
        .drain(&mut |_| panic!("observation replay"))
        .unwrap();
    session.close();
    assert_eq!(record.lock().unwrap().destroys, 1);
}

fn restored_sony_session<D: HidDriver>(driver: &D, feature: u8)
where
    D::State: PartialEq + std::fmt::Debug,
{
    let identity = [2, 1, 2, 3, 4, 5];
    let (mut first, one) = rig_with_address(
        driver,
        [true; 3],
        identity,
        RealizationTarget::LINUX_UHID_USB,
    );
    first.service(0).unwrap();
    let initial_input = one.lock().unwrap().sent.first().unwrap().clone();
    let neutral = first.state().clone();
    first
        .update(|state| {
            driver
                .apply_digital(
                    state,
                    gr_controller_contract::DigitalControlUpdate::FaceButton {
                        button: gr_controller_contract::FaceButton::South,
                        pressed: true,
                    },
                )
                .map_err(|_| gr_hid::Error::InvalidState)
        })
        .unwrap();
    assert_ne!(first.state(), &neutral);
    let request = RawReverseEvent::HidGetReportRequest {
        request_id: 71,
        report_id: feature,
        report_type: 0,
    };
    one.lock().unwrap().events.push_back(request.clone());
    first.service(1).unwrap();
    let expected = one
        .lock()
        .unwrap()
        .sent
        .iter()
        .find(|frame| {
            matches!(
                frame,
                ProviderFrame::HidGetReportReply { request_id: 71, .. }
            )
        })
        .cloned();
    let expected = expected.expect("completed pairing request");
    one.lock().unwrap().events.push_back(request.clone());
    one.lock()
        .unwrap()
        .fail
        .push_back(ProviderError::WouldBlock);
    first.service(2).unwrap();
    assert!(first.wants_write());
    first.close().unwrap();
    first.close().unwrap();
    assert_eq!(one.lock().unwrap().destroys, 1);
    assert!(first.service(3).is_err());

    let (mut second, two) = rig_with_address(
        driver,
        [true; 3],
        identity,
        RealizationTarget::LINUX_UHID_USB,
    );
    assert_eq!(second.state(), &neutral);
    second.service(0).unwrap();
    let recreated_input = two.lock().unwrap().sent.first().cloned();
    assert_eq!(recreated_input, Some(initial_input));
    assert!(!second.wants_write());
    assert!(
        !two.lock()
            .unwrap()
            .sent
            .iter()
            .any(|frame| matches!(frame, ProviderFrame::HidGetReportReply { .. }))
    );
    two.lock().unwrap().events.push_back(request);
    second.service(1).unwrap();
    let recreated_reply = two.lock().unwrap().sent.last().cloned();
    assert_eq!(recreated_reply, Some(expected.clone()));
    let ProviderFrame::HidGetReportReply { bytes, status, .. } = expected else {
        panic!("pairing reply");
    };
    assert_eq!(status, 0);
    assert_eq!(&bytes[1..7], &identity);
    second.close().unwrap();
    assert_eq!(two.lock().unwrap().destroys, 1);
}
#[test]
fn restored_sony_identity_does_not_resurrect_requests_or_transport_state() {
    restored_sony_session(&DualSenseDefinition::default(), 9);
    restored_sony_session(&DualShock4Definition::default(), 0x12);
}

fn neutralization_is_transactional<D: HidDriver>(driver: D)
where
    D::State: PartialEq + std::fmt::Debug,
{
    let expected = driver.neutral_state();
    let (session, record) = evdev_rig(driver);
    let association = crate::ControllerAssociation {
        companions: Vec::new(),
        requested_physical_path: Some("virtual/controller/fresh-creation".into()),
        requested_unique_id: None,
        observed_host_path: Some("/sys/devices/virtual/input/input123".into()),
    };
    let mut session = session.with_association(association.clone());
    session
        .apply_digital(gr_controller_contract::DigitalControlUpdate::FaceButton {
            button: gr_controller_contract::FaceButton::South,
            pressed: true,
        })
        .unwrap();
    session.commit().unwrap();
    let sent = record.lock().unwrap().sent.len();
    session.neutralize().unwrap();
    assert_eq!(session.state(), &expected);
    assert_eq!(
        record.lock().unwrap().sent.len(),
        sent,
        "neutralization must not perform I/O"
    );
    assert!(session.is_dirty());
    record
        .lock()
        .unwrap()
        .fail
        .push_back(ProviderError::WouldBlock);
    assert!(session.commit().is_err());
    assert_eq!(session.state(), &expected);
    assert!(session.is_dirty());
    session.commit().unwrap();
    assert!(!session.is_dirty());
    let before = session.state().clone();
    assert!(session.update_state(|_| Err(ControlError::Closed)).is_err());
    assert_eq!(session.state(), &before);
    session.close();
    assert!(matches!(session.neutralize(), Err(ControlError::Closed)));
    assert_eq!(session.state(), &before);
    assert_eq!(
        session.association(),
        &association,
        "creation evidence survives terminal cleanup"
    );
    assert_eq!(session.association().role(), "primary");
    session.close();
    assert_eq!(record.lock().unwrap().destroys, 1);
}
#[test]
fn all_family_neutralization_is_one_edit_with_retryable_delivery_and_terminal_close() {
    neutralization_is_transactional(DualSenseDefinition::default());
    neutralization_is_transactional(DualShock4Definition::default());
    neutralization_is_transactional(SwitchProDefinition::default());
    neutralization_is_transactional(Xbox360Definition);
}

#[test]
fn switch_rumble_set_completes_exactly_and_rejects_missing_counter_or_motor_bytes() {
    for length in 0..=64 {
        let (mut rt, io) = rig(&SwitchProDefinition::default(), [true, true, false]);
        rt.service(0).unwrap();
        let mut bytes = vec![0x10];
        bytes.extend(vec![0; length]);
        io.lock()
            .unwrap()
            .events
            .push_back(RawReverseEvent::HidSetReportRequest {
                request_id: 44,
                report_id: 0x10,
                report_type: 1,
                bytes,
            });
        rt.service(1).unwrap();
        let replies: Vec<_> = io
            .lock()
            .unwrap()
            .sent
            .iter()
            .filter_map(|frame| match frame {
                ProviderFrame::HidSetReportReply { request_id, status } => {
                    Some((*request_id, *status))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            replies,
            vec![(44, if (9..=63).contains(&length) { 0 } else { -22 })]
        );
        rt.service(2).unwrap();
        rt.close().unwrap();
        rt.close().unwrap();
        assert_eq!(io.lock().unwrap().destroys, 1);
    }
}

fn sony_hat_positions<D: HidDriver>(driver: &D, offset: usize) {
    use gr_controller_contract::{DigitalControlUpdate, DpadDirection};
    let mut state = driver.neutral_state();
    for (direction, hat) in [
        (DpadDirection::Up, 0),
        (DpadDirection::Right, 2),
        (DpadDirection::Down, 4),
        (DpadDirection::Left, 6),
    ] {
        for pressed in [true, false, true, false] {
            driver
                .apply_digital(
                    &mut state,
                    DigitalControlUpdate::Dpad { direction, pressed },
                )
                .unwrap();
            let ProviderFrame::HidInput { bytes, .. } = driver
                .encode(
                    gr_realization_api::RealizationSelection {
                        controller: driver.controller_id(),
                        target: RealizationTarget::LINUX_UHID_USB,
                    },
                    &state,
                )
                .unwrap()
            else {
                panic!("HID")
            };
            assert_eq!(bytes[offset] & 15, if pressed { hat } else { 8 });
        }
    }
}
#[test]
fn sony_hid_dpad_directions_and_releases_match_native_hat_positions() {
    sony_hat_positions(&DualSenseDefinition::default(), 7);
    sony_hat_positions(&DualShock4Definition::default(), 4);
}

fn sony_held_input_survives_consumer_reopen<D: HidDriver>(driver: &D, hat_offset: usize) {
    let (mut runtime, record) = rig(driver, [true; 3]);
    runtime
        .update(|state| {
            driver
                .apply_digital(
                    state,
                    gr_controller_contract::DigitalControlUpdate::Dpad {
                        direction: gr_controller_contract::DpadDirection::Up,
                        pressed: true,
                    },
                )
                .unwrap();
            Ok(())
        })
        .unwrap();
    for (step, lifecycle) in [
        gr_hid::Lifecycle::Open,
        gr_hid::Lifecycle::Close,
        gr_hid::Lifecycle::Open,
    ]
    .into_iter()
    .enumerate()
    {
        record
            .lock()
            .unwrap()
            .events
            .push_back(RawReverseEvent::HidLifecycle(lifecycle));
        runtime
            .service(u64::try_from(step).unwrap() * 4000)
            .unwrap();
        assert!(!runtime.is_closed());
        let record = record.lock().unwrap();
        let Some(ProviderFrame::HidInput { bytes, .. }) = record.sent.last() else {
            panic!("held input report")
        };
        assert_eq!(
            bytes[hat_offset] & 15,
            0,
            "library must not inject neutral on consumer reopen"
        );
        assert_eq!(record.sent.len(), step + 1);
    }
    runtime.close().unwrap();
    runtime.close().unwrap();
    assert_eq!(record.lock().unwrap().destroys, 1);
    assert!(runtime.service(12000).is_err());
}
#[test]
fn sony_first_report_and_consumer_reopen_preserve_held_up() {
    sony_held_input_survives_consumer_reopen(&DualSenseDefinition::default(), 7);
    sony_held_input_survives_consumer_reopen(&DualShock4Definition::default(), 4);
}

#[test]
fn xbox_series_bluetooth_first_open_refreshes_neutral_without_an_edit() {
    let driver = crate::xbox_series::XboxSeriesDefinition::default();
    let (mut runtime, record) = rig(&driver, [true, true, false]);
    let start = gr_hid::Lifecycle::Start {
        numbered_input: true,
        numbered_output: true,
        numbered_feature: false,
    };
    record
        .lock()
        .unwrap()
        .events
        .push_back(RawReverseEvent::HidLifecycle(start));
    runtime.service(0).unwrap();
    {
        let mut record = record.lock().unwrap();
        assert_eq!(record.sent.len(), 1);
        record.sent.clear();
        record
            .events
            .push_back(RawReverseEvent::HidLifecycle(gr_hid::Lifecycle::Open));
    }
    runtime.service(1).unwrap();
    let record = record.lock().unwrap();
    assert_eq!(
        record.sent.as_slice(),
        &[ProviderFrame::HidInput {
            report_id: Some(1),
            bytes: vec![0, 128, 0, 128, 0, 128, 0, 128, 0, 0, 0, 0, 0, 0, 0, 0],
        }]
    );
    // A default-zero payload would pin unsigned sticks at their minimum.
    assert!(!matches!(
        record.sent.first(),
        Some(ProviderFrame::HidInput { bytes, .. }) if bytes.iter().all(|byte| *byte == 0)
    ));
}

#[test]
fn xbox_series_bluetooth_first_open_uses_edited_state() {
    use crate::xbox_series::XboxSeriesButton as Button;

    let driver = crate::xbox_series::XboxSeriesDefinition::default();
    let (mut runtime, record) = rig(&driver, [true, true, false]);
    record
        .lock()
        .unwrap()
        .events
        .push_back(RawReverseEvent::HidLifecycle(gr_hid::Lifecycle::Start {
            numbered_input: true,
            numbered_output: true,
            numbered_feature: false,
        }));
    runtime.service(0).unwrap();
    runtime
        .update(|state| {
            state.sticks = [[1234, -1234], [0, i16::MIN]];
            state.set_triggers(17, 1023).unwrap();
            state.set_button(Button::A, true);
            state.set_button(Button::DpadUp, true);
            Ok(())
        })
        .unwrap();
    {
        let mut record = record.lock().unwrap();
        record.sent.clear();
        record
            .events
            .push_back(RawReverseEvent::HidLifecycle(gr_hid::Lifecycle::Open));
    }
    runtime.service(1).unwrap();
    assert_eq!(
        record.lock().unwrap().sent.as_slice(),
        &[ProviderFrame::HidInput {
            report_id: Some(1),
            bytes: vec![210, 132, 46, 123, 0, 128, 0, 0, 17, 0, 255, 3, 1, 1, 0, 0],
        }]
    );
}

#[test]
fn xbox_series_uinput_neutral_frame_remains_evdev() {
    let (mut session, record) = evdev_rig(crate::xbox_series::XboxSeriesDefinition::default());
    session.commit().unwrap();
    let record = record.lock().unwrap();
    let Some(ProviderFrame::Evdev(events)) = record.sent.first() else {
        panic!("Xbox Series uinput must emit evdev");
    };
    assert_eq!(
        events
            .last()
            .map(|event| (event.event_type, event.code, event.value)),
        Some((0, 0, 0))
    );
}

#[test]
fn worker_output_loss_is_reported_and_retained_after_close() {
    let record = Arc::new(Mutex::new(WorkerRecord::default()));
    let mut controller = crate::create_dualsense_usb_worker(Box::new(FakeWorker(record.clone())));
    assert_eq!(controller.dropped_output_events(), 0);
    record.lock().unwrap().lost_outputs = 17;
    controller.service(&mut |_| {}).unwrap();
    assert_eq!(controller.dropped_output_events(), 17);
    controller.close();
    controller.close();
    assert_eq!(controller.dropped_output_events(), 17);
    assert_eq!(record.lock().unwrap().closes, 1);
}

#[test]
fn all_hid_protocols_observe_lifecycle_in_order_without_replay() {
    fn check<D: HidDriver>(driver: &D, numbered: [bool; 3]) {
        let (mut runtime, record) = rig(driver, numbered);
        let events = [
            gr_hid::Lifecycle::Start {
                numbered_input: numbered[0],
                numbered_output: numbered[1],
                numbered_feature: numbered[2],
            },
            gr_hid::Lifecycle::Open,
            gr_hid::Lifecycle::Close,
            gr_hid::Lifecycle::Stop,
        ];
        for event in events {
            record
                .lock()
                .unwrap()
                .events
                .push_back(RawReverseEvent::HidLifecycle(event));
            assert_eq!(
                runtime.service(0).unwrap(),
                [RawReverseEvent::HidLifecycle(event)]
            );
            assert!(runtime.service(0).unwrap().is_empty());
        }
        runtime.close().unwrap();
        runtime.close().unwrap();
        assert_eq!(record.lock().unwrap().destroys, 1);
    }
    check(&DualSenseDefinition::default(), [true; 3]);
    check(&DualShock4Definition::default(), [true; 3]);
    check(&SwitchProDefinition::default(), [true, true, false]);
    check(&Xbox360Definition, [false; 3]);
}

pub(crate) fn snapshot_session<D: HidDriver>(
    driver: D,
    target: RealizationTarget,
    numbered: [bool; 3],
) -> (ControllerSession<D>, Arc<Mutex<Record>>) {
    if matches!(
        target,
        RealizationTarget::LINUX_UHID_USB | RealizationTarget::LINUX_UHID_BLUETOOTH
    ) {
        let identity = super::test_address(2);
        let (runtime, io) = rig_with_address(&driver, numbered, identity, target);
        io.lock()
            .unwrap()
            .events
            .push_back(RawReverseEvent::HidLifecycle(gr_hid::Lifecycle::Start {
                numbered_input: numbered[0],
                numbered_output: numbered[1],
                numbered_feature: numbered[2],
            }));
        (
            ControllerSession::injected_hid(driver, runtime, identity, target),
            io,
        )
    } else {
        let io = Arc::new(Mutex::new(Record::default()));
        let session = super::injected_native(driver, target, Box::new(Fake(io.clone()))).unwrap();
        (session, io)
    }
}

pub(crate) fn input_validation_session<D: HidDriver>(
    driver: D,
    target: RealizationTarget,
    numbered: [bool; 3],
) -> ControllerSession<D>
where
    D::State: Default,
{
    if target == RealizationTarget::LINUX_USBIP_USB_AUDIO {
        let selection = gr_realization_api::RealizationSelection {
            controller: driver.controller_id(),
            target,
        };
        let bridge = FakeWorker(Arc::new(Mutex::new(WorkerRecord::default())));
        ControllerSession::worker(driver, selection, Box::new(bridge))
    } else {
        snapshot_session(driver, target, numbered).0
    }
}

macro_rules! assert_input_rejected {
    ($controller:ident, $candidate:expr, $setter:expr, $error:expr) => {{
        use crate::common::session_tests::{ControllerFixture as _, InputFixture as _};

        let previous = $controller.test_state().clone();
        let dirty = $controller.is_dirty();
        let error = $error;
        assert_eq!($setter, Err(error.clone()));
        assert_eq!($controller.test_state(), &previous);
        assert_eq!($controller.is_dirty(), dirty);
        assert_eq!(
            $controller.set_inputs($candidate.test_into_inputs()),
            Err(error)
        );
        assert_eq!($controller.test_state(), &previous);
        assert_eq!($controller.is_dirty(), dirty);
    }};
}
pub(crate) use assert_input_rejected;

macro_rules! check_opposing_dpad {
    ($controller:ident, $hat:expr) => {{
        use crate::common::session_tests::{ControllerFixture as _, InputFixture as _};

        use gr_controller_contract::DpadDirection::{Down, Left, Right, Up};
        for (first, opposite) in [(Up, Down), (Left, Right)] {
            $controller.neutralize().unwrap();
            $controller
                .set_digital(DigitalControlUpdate::Dpad {
                    direction: first,
                    pressed: true,
                })
                .unwrap();
            let update = DigitalControlUpdate::Dpad {
                direction: opposite,
                pressed: true,
            };
            let mut candidate = $controller.test_state().clone();
            candidate.test_inputs_mut().set_digital(update);
            if $hat {
                let error = ControlError::UnsupportedControl {
                    control: "opposing D-pad directions on a hat",
                };
                assert!($controller.is_dirty());
                crate::common::session_tests::assert_input_rejected!(
                    $controller,
                    candidate.clone(),
                    $controller.set_digital(update),
                    error.clone()
                );
                $controller.commit().unwrap();
                assert!(!$controller.is_dirty());
                crate::common::session_tests::assert_input_rejected!(
                    $controller,
                    candidate,
                    $controller.set_digital(update),
                    error
                );
            } else {
                $controller.set_digital(update).unwrap();
                assert_eq!($controller.test_state(), &candidate);
                $controller
                    .set_inputs(candidate.clone().test_into_inputs())
                    .unwrap();
                assert_eq!($controller.test_state(), &candidate);
            }
        }
    }};
}
pub(crate) use check_opposing_dpad;

pub(crate) fn assert_snapshot_report(
    actual: &ProviderFrame,
    expected: &ProviderFrame,
    clock_masks: &[(usize, u8)],
) {
    if let (
        ProviderFrame::HidInput { report_id, bytes },
        ProviderFrame::HidInput {
            report_id: expected_id,
            bytes: expected_bytes,
        },
    ) = (actual, expected)
    {
        assert_eq!(*report_id, *expected_id);
        let mut bytes = bytes.clone();
        let mut expected_bytes = expected_bytes.clone();
        for &(index, mask) in clock_masks {
            bytes[index] &= !mask;
            expected_bytes[index] &= !mask;
        }
        assert_eq!(bytes, expected_bytes);
    } else {
        assert_eq!(actual, expected);
    }
}

macro_rules! check_motion_refresh {
    ($controller:ident, $io:ident, $expected:ident, $advance:expr,
     $encoded:expr, $clock_masks:expr) => {{
        use crate::common::session_tests::{ControllerFixture as _, InputFixture as _};

        let motion = $controller.test_state().test_inputs().motion();
        let before = $controller.test_state().clone();
        $controller.set_motion(motion).unwrap();
        $controller
            .edit_inputs(|state| {
                state.set_motion(motion);
                Ok(())
            })
            .unwrap();
        assert_eq!($controller.test_state(), &before);
        $controller.commit().unwrap();
        assert!(!$controller.is_dirty());

        let mut $expected = $controller.test_state().clone();
        ($advance)(&mut $expected);
        $controller.refresh_motion().unwrap();
        assert_eq!($controller.test_state(), &$expected);
        assert!(!$controller.is_dirty());
        crate::common::session_tests::assert_snapshot_report(
            $io.lock().unwrap().sent.last().unwrap(),
            &$encoded,
            $clock_masks,
        );

        ($advance)(&mut $expected);
        $io.lock()
            .unwrap()
            .fail
            .push_back(ProviderError::WouldBlock);
        assert!($controller.refresh_motion().is_err());
        assert_eq!($controller.test_state(), &$expected);
        assert!($controller.is_dirty());
        let failed_attempt = $io.lock().unwrap().attempts.len() - 1;

        $controller.set_motion(motion).unwrap();
        assert_eq!($controller.test_state(), &$expected);
        $controller.commit().unwrap();
        assert_eq!($controller.test_state(), &$expected);
        assert!(!$controller.is_dirty());
        {
            let record = $io.lock().unwrap();
            assert_eq!(
                record.attempts[failed_attempt],
                record.attempts[failed_attempt + 1]
            );
        }

        $controller.close();
        $controller.close();
        assert!($controller.refresh_motion().is_err());
        assert_eq!($controller.test_state(), &$expected);
        assert_eq!($io.lock().unwrap().destroys, 1);
    }};
}
pub(crate) use check_motion_refresh;

macro_rules! check_input_transactions {
    ($controller:ident, $change:expr, $invalid:expr, $report_count:expr) => {{
        use crate::common::session_tests::{ControllerFixture as _, InputFixture as _};

        let change = $change;
        let invalid = $invalid;
        $controller.commit().unwrap();
        let clean = $controller.test_state().clone();
        let outputs = $controller.host_outputs();
        let reports = $report_count;
        $controller.edit_inputs(|_| Ok(())).unwrap();
        $controller
            .set_inputs(clean.clone().test_into_inputs())
            .unwrap();
        assert!(!$controller.is_dirty());
        assert_eq!($controller.test_state(), &clean);
        let error = ControlError::UnsupportedControl {
            control: "synthetic late edit failure",
        };
        for dirty in [false, true] {
            if dirty {
                let mut calls = 0;
                $controller
                    .edit_inputs(|candidate| {
                        calls += 1;
                        change(candidate)
                    })
                    .unwrap();
                assert_eq!(calls, 1);
            }
            let accepted = $controller.test_state().clone();
            assert_eq!($controller.is_dirty(), dirty);
            assert_eq!(
                $controller.edit_inputs(|candidate| {
                    change(candidate)?;
                    Err(error.clone())
                }),
                Err(error.clone()),
            );
            assert_eq!($controller.test_state(), &accepted);
            assert_eq!($controller.is_dirty(), dirty);
            assert!(
                $controller
                    .edit_inputs(|candidate| {
                        change(candidate)?;
                        invalid(candidate)
                    })
                    .is_err()
            );
            assert_eq!($controller.test_state(), &accepted);
            assert_eq!($controller.is_dirty(), dirty);
            $controller.edit_inputs(|_| Ok(())).unwrap();
            $controller
                .set_inputs(accepted.clone().test_into_inputs())
                .unwrap();
            assert_eq!($controller.is_dirty(), dirty);
            assert_eq!($controller.test_state(), &accepted);
        }
        assert_eq!($report_count, reports);
        let accepted = $controller.test_state().clone();
        assert_ne!(accepted, clean);
        assert_eq!($controller.host_outputs(), outputs);
        $controller.commit().unwrap();
        assert!(!$controller.is_dirty());
        $controller.edit_inputs(change).unwrap();
        assert_eq!($controller.test_state(), &accepted);
        assert!(!$controller.is_dirty());
        $controller.neutralize().unwrap();
        $controller.commit().unwrap();
        $controller.neutralize().unwrap();
        assert!(!$controller.is_dirty());
        let neutral = $controller.test_state().clone();
        $controller.close();
        $controller.close();
        assert_eq!(
            $controller.edit_inputs(|_| panic!("closed edit executed")),
            Err(ControlError::Closed),
        );
        assert_eq!($controller.test_state(), &neutral);
    }};
}
pub(crate) use check_input_transactions;

macro_rules! check_snapshot_session {
    ($controller:ident, $io:ident, $snapshot:ident, $expected:ident, $invalid:expr,
     $encoded:expr, $clock_masks:expr) => {{
        use crate::common::session_tests::{ControllerFixture as _, InputFixture as _};

        $controller.service(&mut |_| {}).unwrap();
        $controller.commit().unwrap();
        let before = $controller.test_state().clone();
        let invalid = $invalid;
        if let Some((candidate, error)) = &invalid {
            assert_eq!(
                $controller.set_inputs(candidate.clone().test_into_inputs()),
                Err(error.clone())
            );
            assert_eq!($controller.test_state(), &before);
            assert!(!$controller.is_dirty());
        }
        let reports = $io.lock().unwrap().sent.len();
        $controller
            .set_inputs($snapshot.clone().test_into_inputs())
            .unwrap();
        assert_eq!($controller.test_state(), &$expected);
        assert!($controller.is_dirty());
        assert_eq!($io.lock().unwrap().sent.len(), reports);
        $io.lock()
            .unwrap()
            .fail
            .push_back(ProviderError::WouldBlock);
        assert!($controller.commit().is_err());
        assert!($controller.is_dirty());
        let failed_attempt = $io.lock().unwrap().attempts.len() - 1;
        if let Some((candidate, error)) = invalid {
            assert_eq!(
                $controller.set_inputs(candidate.test_into_inputs()),
                Err(error)
            );
            assert_eq!($controller.test_state(), &$expected);
            assert!($controller.is_dirty());
        }
        $controller.commit().unwrap();
        assert!(!$controller.is_dirty());
        {
            let record = $io.lock().unwrap();
            assert_eq!(
                record.attempts[failed_attempt],
                record.attempts[failed_attempt + 1]
            );
        }
        super::common::session_tests::assert_snapshot_report(
            $io.lock().unwrap().sent.last().unwrap(),
            &$encoded,
            $clock_masks,
        );
        $controller
            .set_inputs($snapshot.clone().test_into_inputs())
            .unwrap();
        assert_eq!($controller.test_state(), &$expected);
        assert!(!$controller.is_dirty());
        $controller.commit().unwrap();
        $controller.neutralize().unwrap();
        $controller.commit().unwrap();
        $controller
            .set_inputs($snapshot.test_into_inputs())
            .unwrap();
        $controller.commit().unwrap();
        super::common::session_tests::assert_snapshot_report(
            $io.lock().unwrap().sent.last().unwrap(),
            &$encoded,
            $clock_masks,
        );
        let mut accepted = $controller.test_state().clone();
        if $controller.0.selection().target == RealizationTarget::LINUX_UHID_USB {
            let pressed = !accepted
                .test_inputs()
                .face_pressed(gr_controller_contract::FaceButton::North);
            accepted.test_inputs_mut().set_digital(
                gr_controller_contract::DigitalControlUpdate::FaceButton {
                    button: gr_controller_contract::FaceButton::North,
                    pressed,
                },
            );
            $controller
                .set_inputs(accepted.clone().test_into_inputs())
                .unwrap();
            $io.lock().unwrap().fail.push_back(ProviderError::Write {
                reason: "synthetic terminal HID write".into(),
            });
            assert!($controller.commit().is_err());
            assert!(!$controller.is_dirty());
            assert_eq!(
                $controller.set_inputs(before.clone().test_into_inputs()),
                Err(ControlError::Closed)
            );
        }
        $controller.close();
        $controller.close();
        assert_eq!(
            $controller.set_inputs(before.test_into_inputs()),
            Err(ControlError::Closed)
        );
        assert_eq!($controller.test_state(), &accepted);
        assert_eq!($io.lock().unwrap().destroys, 1);
    }};
}
pub(crate) use check_snapshot_session;

#[test]
fn usb_workers_receive_only_accepted_whole_states() {
    use gr_controller_contract::{DigitalControlUpdate, DpadDirection, FaceButton};
    macro_rules! check {
        ($create:ident) => {{
            let record = Arc::new(Mutex::new(WorkerRecord::default()));
            let mut controller = crate::$create(Box::new(FakeWorker(record.clone())));
            controller.commit().unwrap();
            let neutral = controller.test_state().clone();
            let mut snapshot = neutral.clone();
            let pressed = !snapshot.test_inputs().face_pressed(FaceButton::North);
            snapshot
                .test_inputs_mut()
                .set_digital(DigitalControlUpdate::FaceButton {
                    button: FaceButton::South,
                    pressed: true,
                });
            snapshot
                .test_inputs_mut()
                .set_digital(DigitalControlUpdate::Dpad {
                    direction: DpadDirection::Up,
                    pressed: true,
                });
            let mut invalid = snapshot.clone();
            invalid
                .test_inputs_mut()
                .set_digital(DigitalControlUpdate::Dpad {
                    direction: DpadDirection::Down,
                    pressed: true,
                });
            assert!(
                controller
                    .set_inputs(invalid.clone().test_into_inputs())
                    .is_err()
            );
            assert_eq!(controller.test_state(), &neutral);
            assert!(!controller.is_dirty());

            controller
                .set_inputs(snapshot.clone().test_into_inputs())
                .unwrap();
            record.lock().unwrap().fail_once = true;
            assert!(controller.commit().is_err());
            assert!(controller.set_inputs(invalid.test_into_inputs()).is_err());
            assert_eq!(controller.test_state(), &snapshot);
            assert!(controller.is_dirty());
            controller.commit().unwrap();
            assert!(!controller.is_dirty());
            assert_eq!(
                record.lock().unwrap().attempts,
                [neutral.clone(), snapshot.clone(), snapshot.clone(),]
            );

            controller.neutralize().unwrap();
            controller.commit().unwrap();
            controller
                .set_inputs(snapshot.clone().test_into_inputs())
                .unwrap();
            controller.commit().unwrap();
            assert_eq!(record.lock().unwrap().attempts.last(), Some(&snapshot));

            snapshot
                .test_inputs_mut()
                .set_digital(DigitalControlUpdate::FaceButton {
                    button: FaceButton::North,
                    pressed,
                });
            controller
                .set_inputs(snapshot.clone().test_into_inputs())
                .unwrap();
            record.lock().unwrap().fail_output = true;
            assert!(controller.service(&mut |_| {}).is_err());
            assert!(controller.commit().is_err());
            assert_eq!(
                controller.set_inputs(neutral.test_into_inputs()),
                Err(ControlError::Closed)
            );
            assert_eq!(controller.test_state(), &snapshot);
            assert!(controller.is_dirty());
            controller.close();
            assert_eq!(record.lock().unwrap().closes, 1);
        }};
    }
    check!(create_dualsense_usb_worker);
    check!(create_dualshock4_usb_worker);
    check!(create_xbox360_usb_worker);
}

#[test]
fn usb_workers_refresh_motion_explicitly_and_retry_one_sample() {
    macro_rules! check {
        ($create:ident) => {{
            let record = Arc::new(Mutex::new(WorkerRecord::default()));
            let mut controller = crate::$create(Box::new(FakeWorker(record.clone())));
            controller.commit().unwrap();
            let motion = controller.test_state().test_inputs().motion();
            let before = controller.test_state().clone();
            controller.set_motion(motion).unwrap();
            assert_eq!(controller.test_state(), &before);
            controller.refresh_motion().unwrap();
            let refreshed = controller.test_state().clone();
            assert_ne!(refreshed, before);
            assert_eq!(refreshed.test_inputs().motion(), motion);
            assert_eq!(record.lock().unwrap().attempts.last(), Some(&refreshed));
            assert!(!controller.is_dirty());

            record.lock().unwrap().fail_once = true;
            assert!(controller.refresh_motion().is_err());
            let pending = controller.test_state().clone();
            assert_ne!(pending, refreshed);
            assert!(controller.is_dirty());
            controller.set_motion(motion).unwrap();
            controller.commit().unwrap();
            assert_eq!(controller.test_state(), &pending);
            let record_guard = record.lock().unwrap();
            let attempts = &record_guard.attempts;
            assert_eq!(attempts[attempts.len() - 2], pending);
            assert_eq!(attempts.last(), Some(&pending));
            drop(record_guard);
            controller.close();
            controller.close();
            assert!(controller.refresh_motion().is_err());
            assert_eq!(controller.test_state(), &pending);
            assert_eq!(record.lock().unwrap().closes, 1);
        }};
    }
    check!(create_dualsense_usb_worker);
    check!(create_dualshock4_usb_worker);
}

#[test]
fn worker_input_transactions_preserve_clean_dirty_and_closed_boundaries() {
    macro_rules! check {
        ($create:ident, $state:ty) => {{
            let record = Arc::new(Mutex::new(WorkerRecord::default()));
            let mut controller = crate::$create(Box::new(FakeWorker(record.clone())));
            check_input_transactions!(
                controller,
                |state: &mut $state| {
                    state.set_digital(gr_controller_contract::DigitalControlUpdate::FaceButton {
                        button: gr_controller_contract::FaceButton::South,
                        pressed: true,
                    });
                    state.set_digital(gr_controller_contract::DigitalControlUpdate::Dpad {
                        direction: gr_controller_contract::DpadDirection::Up,
                        pressed: true,
                    });
                    Ok(())
                },
                |state: &mut $state| {
                    state.set_digital(gr_controller_contract::DigitalControlUpdate::Dpad {
                        direction: gr_controller_contract::DpadDirection::Down,
                        pressed: true,
                    });
                    Ok(())
                },
                record.lock().unwrap().attempts.len()
            );
            assert_eq!(record.lock().unwrap().closes, 1);
        }};
    }
    check!(create_dualsense_usb_worker, crate::DualSenseInputs);
    check!(create_dualshock4_usb_worker, crate::DualShock4Inputs);
    check!(create_xbox360_usb_worker, crate::Xbox360Inputs);
}

#[test]
fn required_protocol_conversion_refuses_workers_and_cleans_up_once() {
    use gr_controller_contract::RealizationControllerDefinition;
    for already_closed in [false, true] {
        let driver = DualSenseDefinition::default();
        let selection = gr_realization_api::RealizationSelection {
            controller: driver.controller_id(),
            target: RealizationTarget::LINUX_USBIP_USB_AUDIO,
        };
        let record = Arc::new(Mutex::new(WorkerRecord::default()));
        let mut session =
            ControllerSession::worker(driver, selection, Box::new(FakeWorker(record.clone())));
        if already_closed {
            session.close();
        }
        let converted =
            session.require_protocol(|| panic!("worker must not construct a native protocol"));
        assert!(matches!(converted, Err(ProviderError::Unsupported { .. })));
        assert_eq!(record.lock().unwrap().closes, 1);
    }
}

#[path = "session/journal_tests.rs"]
mod journal_tests;
