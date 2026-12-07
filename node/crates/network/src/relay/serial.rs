//! The serial host link to a relay (USB, 8N1, no flow control): a reader thread feeds the transport; writes go straight to
//! the port. The port is opened with the `serialport` crate (OPEN-110) so the same code runs on Linux, macOS and Windows.
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bitmesh_contracts::NetError;

use super::transport::RelayTransport;

pub(super) fn open(path: &str, baud: u32) -> Result<Arc<RelayTransport>, NetError> {
    let port = serialport::new(path, baud)
        .data_bits(serialport::DataBits::Eight)
        .parity(serialport::Parity::None)
        .stop_bits(serialport::StopBits::One)
        .flow_control(serialport::FlowControl::None)
        .timeout(Duration::from_millis(200))
        .open()
        .map_err(|e| NetError::Unreachable(format!("serial port {path}: {e}")))?;
    let mut reader = port.try_clone().map_err(|e| NetError::Unreachable(format!("serial port {path}: {e}")))?;
    let writer = Mutex::new(port);
    let transport = RelayTransport::external(move |bytes| {
        let mut w = writer.lock().map_err(|_| "serial writer poisoned".to_string())?;
        w.write_all(&bytes).and_then(|_| w.flush()).map_err(|e| e.to_string())
    });
    let weak = Arc::downgrade(&transport);
    std::thread::Builder::new()
        .name("relay-serial-rx".into())
        .spawn(move || {
            let mut buf = [0u8; 512];
            loop {
                let Some(t) = weak.upgrade() else { return };
                if t.is_closed() {
                    return;
                }
                match reader.read(&mut buf) {
                    Ok(0) => {}
                    Ok(n) => t.feed(&buf[..n]),
                    Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {}
                    Err(_) => {
                        t.close(); // the cable was pulled
                        return;
                    }
                }
            }
        })
        .map_err(|e| NetError::Other(format!("serial reader thread: {e}")))?;
    Ok(transport)
}
