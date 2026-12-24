//! The commands that read what Gamme knows (`docs/cli.md`), without a window.

use serde_json::Value;

use crate::config::Settings;
use crate::midi_out::Ports;

/// The MIDI ports seen, and what the settings make of them.
fn midi(_: &dyn Ports, _: &Settings) -> Value {
    Value::Null
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::midi_out::testing::FakePorts;

    #[test]
    fn the_ports_are_named_as_the_settings_name_them() {
        let ports = FakePorts::new(
            &["Digital Piano MIDI 1 20:0"],
            &[
                "Keystation MIDI 1 40:0",
                "Keystation MIDI 1 41:0",
                "Midi Through:Midi Through Port-0 42:0",
            ],
        );
        let mut settings = Settings::default();
        let input = |name: &str, listened: bool| json!({"name": name, "listened": listened});
        let through = "Midi Through:Midi Through Port-0";
        assert_eq!(
            midi(&ports, &settings),
            json!({
                "inputs": [
                    input("Keystation MIDI 1", true),
                    input("Keystation MIDI 1 (2)", true),
                    input(through, false),
                ],
                "outputs": [{"name": "Digital Piano MIDI 1", "chosen": false}],
            })
        );
        settings.midi_in = Some("Keystation MIDI 1 (2)".to_owned());
        settings.midi_out = Some("Digital Piano MIDI 1".to_owned());
        assert_eq!(
            midi(&ports, &settings),
            json!({
                "inputs": [
                    input("Keystation MIDI 1", false),
                    input("Keystation MIDI 1 (2)", true),
                    input(through, false),
                ],
                "outputs": [{"name": "Digital Piano MIDI 1", "chosen": true}],
            })
        );
        assert_eq!(ports.input_connections() + ports.connections(), 0);
    }

    #[test]
    fn ports_that_cannot_be_asked_for_are_not_told_as_none() {
        let ports = FakePorts::new(&[], &[]);
        ports.cannot_look();
        let told = midi(&ports, &Settings::default());
        assert_eq!(told, json!({"inputs": null, "outputs": null}));
    }
}
