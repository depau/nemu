//! The window about the USB cable. It is a window of its own, because the user needs the
//! phone at the same time, which asks for the USB mode.

use eframe::egui::{self, CentralPanel, RichText, ScrollArea, ViewportBuilder, ViewportId};
use nemu_host::{Cable, End, Phone, Ports, BUS_ID};

/// What the user copies, and for what (docs/research/2026-12-27-rm561-usb.md, section 12.2).
fn texts(Ports { usbip, redir, .. }: Ports) -> [(&'static str, &'static str, String); 4] {
    let port = if usbip == 3240 { String::new() } else { format!("--tcp-port {usbip} ") };
    [
        (
            "QEMU",
            "Add this when you start the virtual machine.",
            format!(
                "-device piix3-usb-uhci,id=nemu -chardev socket,id=nemu,host=127.0.0.1,port={redir},reconnect-ms=1000 \
                 -device usb-redir,chardev=nemu,bus=nemu.0"
            ),
        ),
        (
            "libvirt",
            "Save this as nemu-usb.xml.",
            format!(
                "<redirdev bus='usb' type='tcp'>\n  <source mode='connect' host='127.0.0.1' service='{redir}'>\n    \
                 <reconnect enabled='yes' timeout='1'/>\n  </source>\n</redirdev>\n"
            ),
        ),
        (
            "",
            "Then run this. Replace VM with the name of your virtual machine.",
            "virsh -c qemu:///system attach-device VM nemu-usb.xml --live".into(),
        ),
        (
            "This computer, with Linux",
            "Needs root and the usbip tool. After you change the USB mode on the phone, run it again.",
            format!("sudo modprobe vhci-hcd\nsudo usbip {port}attach -r 127.0.0.1 -b {BUS_ID}\n"),
        ),
    ]
}

/// False if the user has closed the window.
pub fn show(ctx: &egui::Context, phone: &Phone, cable: Cable) -> bool {
    let builder = ViewportBuilder::default().with_title("USB cable – Nemu").with_inner_size([520.0, 560.0]);
    ctx.show_viewport_immediate(ViewportId::from_hash_of("cable"), builder, |ui, _| {
        CentralPanel::default().show(ui, |ui| {
            ScrollArea::vertical().show(ui, |ui| {
                let mut plugged = cable != Cable::Unplugged;
                ui.radio_value(&mut plugged, false, "Unplugged");
                ui.radio_value(&mut plugged, true, "Computer or virtual machine");
                if plugged != (cable != Cable::Unplugged) {
                    phone.plug_cable(if plugged { End::THIS_COMPUTER } else { End::Nothing });
                }
                ui.add_space(8.0);
                let ports = match cable {
                    Cable::Unplugged | Cable::Nemu(_) | Cable::NoNetwork(_) => return,
                    Cable::Waiting(ports) => {
                        ui.label("Waiting for a computer. Only programs on this one can connect.");
                        ports
                    }
                    Cable::Connected(ports, _) => {
                        ui.label("Connected.");
                        ports
                    }
                };
                for (title, hint, text) in texts(ports) {
                    ui.add_space(12.0);
                    if !title.is_empty() {
                        ui.heading(title);
                    }
                    ui.label(hint);
                    ui.label(RichText::new(&text).monospace());
                    if ui.button("Copy").clicked() {
                        ui.ctx().copy_text(text);
                    }
                }
            });
        });
        !ui.input(|i| i.viewport().close_requested())
    })
}
