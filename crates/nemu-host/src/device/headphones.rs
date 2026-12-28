//! The default output of PulseAudio or pipewire-pulse. ALSA alone does not describe its route.

use std::ffi::CStr;
use std::sync::Once;
use std::time::Duration;

use futures::executor::block_on;
use pulseaudio::protocol::{port_info::{PortAvailable, PortType}, Prop, SinkInfo, DEFAULT_SINK};

fn connected(sink: &SinkInfo) -> Option<bool> {
    if let Some(port) = sink.ports.get(sink.active_port) {
        if port.available == PortAvailable::No {
            return Some(false);
        }
        match port.port_type {
            PortType::Headphones | PortType::Headset | PortType::Earpiece | PortType::Handsfree => return Some(true),
            PortType::Speaker | PortType::Line | PortType::Spdif | PortType::Hdmi | PortType::Tv | PortType::Car | PortType::Hifi => return Some(false),
            _ => {}
        }
        // Older servers have names, but no port type.
        let name = port.name.to_bytes();
        if name.windows(9).any(|s| s == b"headphone") || name.windows(7).any(|s| s == b"headset") {
            return Some(true);
        }
        if name == b"analog-output-speaker" || name == b"analog-output-lineout" {
            return Some(false);
        }
    }
    let form = CStr::from_bytes_with_nul(sink.props.get(Prop::DeviceFormFactor)?).ok()?.to_bytes();
    match form {
        b"headphone" | b"headset" | b"hands-free" | b"earpiece" | b"hearing-aid" => Some(true),
        b"speaker" | b"hifi" | b"car" | b"tv" => Some(false),
        _ => None,
    }
}

pub fn watch() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let _ = std::thread::Builder::new().name("nemu-headphones".into()).spawn(|| loop {
            if let Ok(client) = pulseaudio::Client::from_env(c"nemu") {
                while let Ok(sink) = block_on(client.sink_info_by_name(DEFAULT_SINK.to_owned())) {
                    super::set_device_headset(connected(&sink));
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
            super::set_device_headset(None);
            std::thread::sleep(Duration::from_secs(1));
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use pulseaudio::protocol::port_info::{PortDirection, PortInfo};

    #[test]
    fn the_active_route_counts_not_an_unused_headphone_socket() {
        let port = |name, port_type| PortInfo {
            name: std::ffi::CString::new(name).unwrap(), port_type, description: None,
            dir: PortDirection::Input, priority: 0, available: PortAvailable::Yes, availability_group: None,
        };
        let mut sink = SinkInfo {
            ports: vec![port("speaker", PortType::Speaker), port("headset", PortType::Headset)],
            ..Default::default()
        };
        assert_eq!(connected(&sink), Some(false));
        sink.active_port = 1;
        assert_eq!(connected(&sink), Some(true));
        sink.ports[1].available = PortAvailable::No;
        assert_eq!(connected(&sink), Some(false));
        sink.ports = vec![port("analog-output-headphones", PortType::Unknown)];
        sink.active_port = 0;
        assert_eq!(connected(&sink), Some(true));
        sink.ports.clear();
        assert_eq!(connected(&sink), None);
        for form in [c"headset", c"headphone", c"hearing-aid"] {
            sink.props.set(Prop::DeviceFormFactor, form);
            assert_eq!(connected(&sink), Some(true));
        }
        sink.props.set(Prop::DeviceFormFactor, c"speaker");
        assert_eq!(connected(&sink), Some(false));
    }
}
