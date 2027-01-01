//! Loss-aware replay of controller-owned host output.
pub use crate::common::host_output_journal::{
    HostOutputCursor, HostOutputKind, HostOutputPosition, HostOutputReadError, JournalCounters,
    SequenceGap, StreamCloseReason, StreamEpoch, StreamTerminal,
};

use crate::common::host_output_journal::{HostOutputJournal, JournalLimits, JournalPayload};
use gr_hid::{Lifecycle, ReplyError, Report, ReportType};
use gr_realization_api::{ForceFeedbackEffect, ForceFeedbackEvent, ProviderError, RumbleEffect};
use std::sync::{Arc, Mutex, MutexGuard};

macro_rules! journal_reads {
    ($field:tt, $command:ty) => {
        /// Cursor at sequence 1 of this controller incarnation, even after close.
        /// # Errors
        /// Returns Unsupported for a realization without an in-process journal.
        pub fn host_output_cursor(
            &self,
        ) -> Result<$crate::host_output::HostOutputCursor, $crate::host_output::HostOutputReadError>
        {
            self.$field.host_output_cursor()
        }

        /// Read a bounded replay batch with loss and terminal status.
        /// # Errors
        /// Returns an error for a different epoch, an invalid cursor or batch
        /// size, or a realization without an in-process journal.
        pub fn read_host_output(
            &self,
            cursor: $crate::host_output::HostOutputCursor,
            max_batch: usize,
        ) -> Result<
            $crate::host_output::HostOutputRead<$command>,
            $crate::host_output::HostOutputReadError,
        > {
            self.$field.read_host_output(cursor, max_batch)
        }
    };
}
pub(crate) use journal_reads;

/// How a host submitted the report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostHidSubmission {
    Output,
    SetReport,
}

/// Original numbered or unnumbered HID report. The wire bytes include the ID
/// when present and retain native padding and trailers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostHidReport {
    pub submission: HostHidSubmission,
    pub report_type: ReportType,
    pub report_id: Option<u8>,
    wire: Box<[u8]>,
}

impl HostHidReport {
    /// Complete HID wire bytes, with the ID when the report is numbered.
    #[must_use]
    pub fn wire(&self) -> &[u8] {
        &self.wire
    }

    /// Decode the original ID-excluded payload with a caller-supplied pure decoder.
    /// The report has already passed journal admission; this does not replay it.
    #[must_use]
    pub fn decode_payload<T>(&self, decoder: fn(Option<u8>, &[u8]) -> Option<T>) -> Option<T> {
        let payload = if self.report_id.is_some() {
            self.wire.get(1..)?
        } else {
            self.wire.as_ref()
        };
        decoder(self.report_id, payload)
    }

    pub(crate) fn new(submission: HostHidSubmission, report: &Report) -> Self {
        Self {
            submission,
            report_type: report.kind,
            report_id: report.id(),
            wire: report.wire().into_boxed_slice(),
        }
    }
}

/// Accepted output for the selected family and realization.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HostOutputCommand<C> {
    Hid { command: C, report: HostHidReport },
    ForceFeedback(HostForceFeedbackCommand),
}

/// Conventional evdev force feedback, in the units of the uploaded native effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HostForceFeedbackCommand {
    Upload {
        effect: RumbleEffect,
    },
    Play {
        effect: RumbleEffect,
        repetitions: u32,
    },
    Stop {
        effect: RumbleEffect,
    },
    Erase {
        effect_id: u32,
    },
}

impl HostForceFeedbackCommand {
    /// Return the conventional playback view of an accepted play or stop.
    /// Upload and erase are not playback. This is a value conversion, not
    /// a new host observation; all effect fields remain unchanged.
    #[must_use]
    pub fn playback_event(&self) -> Option<ForceFeedbackEvent> {
        match self {
            Self::Play {
                effect,
                repetitions,
            } => Some(ForceFeedbackEvent::Playback {
                effect: *effect,
                repetitions: *repetitions,
            }),
            Self::Stop { effect } => Some(ForceFeedbackEvent::Playback {
                effect: *effect,
                repetitions: 0,
            }),
            Self::Upload { .. } | Self::Erase { .. } => None,
        }
    }
}

/// Semantic refusal within a HID report whose rumble was committed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HostHidPartialRejection {
    SwitchSubcommand { subcommand: u8, error: ReplyError },
    WiiSpeakerDataInvalid,
    WiiMemoryWrite { result: u8 },
    WiiMemoryRead { result: Option<u8> },
}

/// Ordered information that does not represent an accepted command.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HostOutputDiagnostic {
    HidLifecycle(Lifecycle),
    HidRejected {
        submission: HostHidSubmission,
        report_type: ReportType,
        report_id: Option<u8>,
        wire_len: usize,
        /// Oversized rejected input is described by its metadata only.
        report: Option<HostHidReport>,
        error: ReplyError,
    },
    HidPartRejected {
        report: HostHidReport,
        rejection: HostHidPartialRejection,
    },
    /// Wired Steam 8-kHz pad-group configuration refused with status 0x10.
    SteamPadStreamRejected {
        report: HostHidReport,
    },
    ForceFeedbackRejected(ForceFeedbackEvent),
    ForceFeedbackInvalidPlayback {
        effect_id: u16,
        value: i32,
    },
}

/// One replay position, including either a command or a diagnostic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostOutputEntry<C> {
    pub position: HostOutputPosition,
    pub kind: HostOutputKind<HostOutputCommand<C>, HostOutputDiagnostic>,
    pub retained_revision_after: Option<u64>,
}

/// Owned, bounded replay result. A gap reply contains no entries. The returned
/// cursor can be saved and resumed while the same controller handle survives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostOutputRead<C> {
    pub gap: Option<SequenceGap>,
    pub records: Vec<HostOutputEntry<C>>,
    pub next_cursor: HostOutputCursor,
    pub oldest_available: u64,
    pub next_sequence: u64,
    pub high_water: Option<u64>,
    pub terminal: Option<StreamTerminal>,
    pub counters: JournalCounters,
}

impl<C> JournalPayload for HostOutputCommand<C> {
    fn payload_bytes(&self) -> usize {
        size_of::<Self>()
            + match self {
                Self::Hid { report, .. } => report.wire.len(),
                Self::ForceFeedback(_) => 0,
            }
    }
}

impl JournalPayload for HostOutputDiagnostic {
    fn payload_bytes(&self) -> usize {
        size_of::<Self>()
            + match self {
                Self::HidRejected {
                    report: Some(report),
                    ..
                }
                | Self::HidPartRejected { report, .. }
                | Self::SteamPadStreamRejected { report } => report.wire.len(),
                _ => 0,
            }
    }
}

type Ring<C> = HostOutputJournal<HostOutputCommand<C>, HostOutputDiagnostic>;

#[derive(Clone, Copy)]
pub(crate) struct FamilyJournalLimits {
    pub(crate) records: usize,
    pub(crate) bytes: usize,
    pub(crate) record_bytes: usize,
    pub(crate) batch: usize,
    pub(crate) hid_wire_bytes: usize,
}

/// The session and its cloneable HID protocol refer to the same journal. An
/// input candidate never writes the journal. Only the host-acceptance paths do.
/// The owning handle serializes access and reads copy a bounded batch.
#[derive(Clone)]
pub(crate) struct Journal<C> {
    ring: Arc<Mutex<Ring<C>>>,
    hid_wire_bytes: usize,
}

impl<C: Clone> Journal<C> {
    pub(crate) fn new(limits: FamilyJournalLimits) -> Result<Self, ProviderError> {
        let largest_command = size_of::<HostOutputCommand<C>>() + limits.hid_wire_bytes;
        let largest_diagnostic = size_of::<HostOutputDiagnostic>() + limits.hid_wire_bytes;
        if limits.record_bytes < largest_command.max(largest_diagnostic) {
            return Err(ProviderError::Open {
                reason: "host output journal cannot hold a largest native record".into(),
            });
        }
        let ring = Ring::new(JournalLimits {
            max_records: limits.records,
            max_payload_bytes: limits.bytes,
            largest_record_bytes: limits.record_bytes,
            max_read_batch: limits.batch,
        })
        .map_err(|error| ProviderError::Open {
            reason: format!("host output journal: {error:?}"),
        })?;
        Ok(Self {
            ring: Arc::new(Mutex::new(ring)),
            hid_wire_bytes: limits.hid_wire_bytes,
        })
    }

    fn ring(&self) -> MutexGuard<'_, Ring<C>> {
        self.ring
            .lock()
            .expect("journal is only accessed by its owner")
    }

    pub(crate) fn cursor(&self) -> HostOutputCursor {
        self.ring().start_cursor()
    }

    pub(crate) fn read(
        &self,
        cursor: HostOutputCursor,
        max_batch: usize,
    ) -> Result<HostOutputRead<C>, HostOutputReadError> {
        let ring = self.ring();
        let read = ring.read(cursor, max_batch)?;
        Ok(HostOutputRead {
            gap: read.gap,
            records: read
                .records
                .into_iter()
                .map(|entry| HostOutputEntry {
                    position: entry.position,
                    kind: entry.kind.clone(),
                    retained_revision_after: entry.retained_revision_after,
                })
                .collect(),
            next_cursor: read.next_cursor,
            oldest_available: read.oldest_available,
            next_sequence: read.next_sequence,
            high_water: read.high_water,
            terminal: read.terminal,
            counters: ring.counters(),
        })
    }

    pub(crate) fn close(&self, reason: StreamCloseReason) {
        self.ring().close(reason);
    }

    pub(crate) fn diagnostic(&self, diagnostic: HostOutputDiagnostic) {
        let _ = self
            .ring()
            .append(HostOutputKind::Diagnostic(diagnostic), None);
    }

    pub(crate) fn hid_rejected(
        &self,
        submission: HostHidSubmission,
        report: &Report,
        error: ReplyError,
    ) {
        let wire_len = report.payload().len() + usize::from(report.id().is_some());
        self.diagnostic(HostOutputDiagnostic::HidRejected {
            submission,
            report_type: report.kind,
            report_id: report.id(),
            wire_len,
            report: (wire_len <= self.hid_wire_bytes)
                .then(|| HostHidReport::new(submission, report)),
            error,
        });
    }

    pub(crate) fn hid_accepted(
        &self,
        submission: HostHidSubmission,
        report: &Report,
        command: C,
        retained_revision: Option<u64>,
        rejection: Option<HostHidPartialRejection>,
    ) {
        let report = HostHidReport::new(submission, report);
        let diagnostic = rejection.map(|rejection| HostOutputDiagnostic::HidPartRejected {
            report: report.clone(),
            rejection,
        });
        let mut ring = self.ring();
        let _ = ring.append(
            HostOutputKind::Accepted(HostOutputCommand::Hid { command, report }),
            retained_revision,
        );
        if let Some(diagnostic) = diagnostic {
            let _ = ring.append(HostOutputKind::Diagnostic(diagnostic), None);
        }
    }

    pub(crate) fn feedback(&self, event: ForceFeedbackEvent, revision: u64) {
        let (command, revision) = match event {
            ForceFeedbackEvent::Uploaded {
                effect: ForceFeedbackEffect::Rumble(effect),
                status: 0,
                ..
            } => (HostForceFeedbackCommand::Upload { effect }, None),
            ForceFeedbackEvent::Erased {
                effect_id,
                status: 0,
                ..
            } => (HostForceFeedbackCommand::Erase { effect_id }, None),
            ForceFeedbackEvent::Playback {
                effect,
                repetitions: 0,
            } => (HostForceFeedbackCommand::Stop { effect }, Some(revision)),
            ForceFeedbackEvent::Playback {
                effect,
                repetitions,
            } => (
                HostForceFeedbackCommand::Play {
                    effect,
                    repetitions,
                },
                Some(revision),
            ),
            _ => return self.diagnostic(HostOutputDiagnostic::ForceFeedbackRejected(event)),
        };
        let _ = self.ring().append(
            HostOutputKind::Accepted(HostOutputCommand::ForceFeedback(command)),
            revision,
        );
    }
}
