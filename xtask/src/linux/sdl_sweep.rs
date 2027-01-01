//! Active SDL stimuli. Sony touch contacts stay inactive on ordinary host seats.
use super::Controller;
use virtualgamepad::{
    DigitalControlUpdate, DpadDirection, DualSenseAxis, DualSenseControl, DualSenseInputs,
    DualSenseTrigger, DualShock4Axis, DualShock4Control, DualShock4Inputs, DualShock4MotionSample,
    DualShock4Trigger, MotionSample, RealizationId, SwitchProAxis, SwitchProControl,
    SwitchProInputs, SwitchProMotionSample, WiiRemoteButton, WiiRemoteInputs,
};

const DPAD: [DpadDirection; 4] = [
    DpadDirection::Up,
    DpadDirection::Right,
    DpadDirection::Down,
    DpadDirection::Left,
];

pub(super) fn profile(controller: &Controller) -> Option<&'static str> {
    let target = match controller {
        Controller::DualSense(c) => c.surface().common().target(),
        Controller::DualShock4(c) => c.surface().common().target(),
        Controller::SwitchPro(c) => c.surface().common().target(),
        Controller::Wii(c) => {
            return Some(if c.surface().target() == RealizationId::LINUX_UINPUT {
                "--wii-core-script"
            } else {
                "--wii-motion-script"
            });
        }
        _ => return None,
    };
    Some(if target == RealizationId::LINUX_UINPUT {
        "--gamepad-script"
    } else {
        "--motion-gamepad-script"
    })
}

#[derive(Clone, Copy)]
struct Sample(i16);
impl Sample {
    fn buttons(self) -> bool {
        (3..=8).contains(&self.0)
    }

    fn dpad(self) -> Option<DpadDirection> {
        let step = usize::try_from(self.0).ok()?;
        let step = step.checked_sub(10)?;
        DPAD.get(step / 5).copied().filter(|_| step % 5 < 4)
    }

    fn sticks(self, low: i16, center: i16, high: i16) -> [i16; 2] {
        match self.0 {
            33..=37 => [low, high],
            40..=44 => [high, low],
            _ => [center; 2],
        }
    }

    fn motion(self) -> ([i16; 3], [i16; 3]) {
        let value = self.0.rem_euclid(128) * 128;
        ([value, -value / 2, 8192], [0, value, -value / 2])
    }
}

macro_rules! sony_inputs {
    ($sample:expr, $motion:expr, $inputs:ident, $axis:ident, $trigger:ident, $sensor:ident,
     $control:ident, $back:ident) => {{
        use $control as B;
        let sample = $sample;
        let mut state = $inputs::default();
        for button in [
            B::Cross,
            B::Circle,
            B::Square,
            B::Triangle,
            B::L1,
            B::R1,
            B::$back,
            B::Options,
            B::PlayStation,
            B::LeftStickPress,
            B::RightStickPress,
        ] {
            state.set_native(button, sample.buttons());
        }
        for direction in DPAD {
            state.set_digital(DigitalControlUpdate::Dpad {
                direction,
                pressed: sample.dpad() == Some(direction),
            });
        }
        let [x, y] = sample
            .sticks(0, 128, 255)
            .map(|value| $axis::new(u8::try_from(value).expect("Sony stick range")));
        state.set_sticks((x, y), (y, x));
        let trigger = $trigger::new(if sample.buttons() { 255 } else { 0 });
        state.set_triggers(trigger, trigger);
        if $motion {
            let (accelerometer, gyroscope) = sample.motion();
            state.set_motion($sensor {
                accelerometer,
                gyroscope,
            });
        }
        state
    }};
}

fn switch_inputs(sample: Sample, motion: bool) -> SwitchProInputs {
    use SwitchProControl as B;
    let mut state = SwitchProInputs::default();
    for button in [
        B::A,
        B::B,
        B::X,
        B::Y,
        B::L,
        B::R,
        B::Zl,
        B::Zr,
        B::Minus,
        B::Plus,
        B::Home,
        B::LeftStickPress,
        B::RightStickPress,
    ] {
        state.set_native(button, sample.buttons());
    }
    for direction in DPAD {
        state.set_digital(DigitalControlUpdate::Dpad {
            direction,
            pressed: sample.dpad() == Some(direction),
        });
    }
    let [x, y] = sample.sticks(i16::MIN, 0, i16::MAX).map(SwitchProAxis::new);
    state.set_sticks((x, y), (y, x));
    if motion {
        let (accelerometer, gyroscope) = sample.motion();
        state.set_motion(SwitchProMotionSample {
            accelerometer,
            gyroscope,
        });
    }
    state
}

fn wii_inputs(sample: Sample) -> WiiRemoteInputs {
    use WiiRemoteButton as B;
    let mut state = WiiRemoteInputs::default();
    for button in [B::A, B::B, B::One, B::Two, B::Plus, B::Minus, B::Home] {
        state.set_button(button, sample.buttons());
    }
    for (direction, button) in DPAD.into_iter().zip([B::Up, B::Right, B::Down, B::Left]) {
        state.set_button(button, sample.dpad() == Some(direction));
    }
    let value = u16::try_from(sample.0.rem_euclid(64)).expect("Wii sweep range");
    state
        .set_accelerometer([320 + value * 4, 512, 640])
        .expect("ten-bit Wii accelerometer");
    state
}

pub(super) fn drive(controller: &mut Controller, step: i16) -> Result<(), String> {
    let sample = Sample(step);
    let motion = profile(controller) == Some("--motion-gamepad-script");
    match controller {
        Controller::DualSense(c) => c.set_inputs(sony_inputs!(
            sample,
            motion,
            DualSenseInputs,
            DualSenseAxis,
            DualSenseTrigger,
            MotionSample,
            DualSenseControl,
            Create
        )),
        Controller::DualShock4(c) => c.set_inputs(sony_inputs!(
            sample,
            motion,
            DualShock4Inputs,
            DualShock4Axis,
            DualShock4Trigger,
            DualShock4MotionSample,
            DualShock4Control,
            Share
        )),
        Controller::SwitchPro(c) => c.set_inputs(switch_inputs(sample, motion)),
        Controller::Wii(c) => c.set_inputs(wii_inputs(sample)),
        _ => return Ok(()),
    }
    .map_err(|error| error.to_string())?;
    controller.commit()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_samples_cover_press_release_axis_endpoints_and_motion() {
        assert!(!Sample(1).buttons());
        assert!(Sample(3).buttons());
        assert!(!Sample(9).buttons());
        assert_eq!((10..30).filter_map(|step| Sample(step).dpad()).count(), 16);
        assert_eq!(Sample(33).sticks(0, 128, 255), [0, 255]);
        assert_eq!(Sample(40).sticks(0, 128, 255), [255, 0]);
        assert_eq!(Sample(50).sticks(0, 128, 255), [128, 128]);
        let neutral = switch_inputs(Sample(50), false);
        assert_eq!(neutral, SwitchProInputs::default());
        assert_ne!(
            switch_inputs(Sample(50), true).motion(),
            switch_inputs(Sample(51), true).motion()
        );
        assert!(wii_inputs(Sample(3)).pressed(WiiRemoteButton::A));
        assert!(!wii_inputs(Sample(9)).pressed(WiiRemoteButton::A));
        assert_ne!(
            wii_inputs(Sample(50)).accelerometer(),
            wii_inputs(Sample(51)).accelerometer()
        );
    }
}
