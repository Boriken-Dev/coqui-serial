//! `serial` mode: bridge a real serial port to a TCP listener. Requires
//! actual hardware (or a locally-visible virtual port) to be useful --
//! nothing in this module can be exercised on the machine this tool was
//! developed on (no COM ports, no com0com). Compiled only when the `serial` feature is
//! enabled (on by default) so the rest of the tool has no `serialport`
//! dependency to carry when this mode is never used.
//!
//! Shape is the usual one for a fan-out device bridge: one thread reads
//! the port and fans bytes out to every connected TCP client; each client
//! connection reads from its own socket and writes to the port. Multiple TCP clients
//! may connect at once (unlike `pair`, which is deliberately one-to-one) --
//! all of them see everything the port sends, and anything any of them
//! sends goes to the port, exactly like several terminals attached to one
//! serial console.

use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serialport::SerialPort;

pub fn run_serial(device: &str, port: u16, baud: u32) -> io::Result<()> {
    let serial = serialport::new(device, baud)
        .timeout(Duration::from_millis(200))
        .open()
        .map_err(|e| io::Error::other(format!("could not open {device}: {e}")))?;

    // The split a blocking-read device bridge needs: one
    // independently-opened handle for the reader thread, one kept for
    // writes, via serialport's own try_clone (SerialPort is Read + Write
    // on one object, and this needs a blocking read on a dedicated thread
    // while any client thread can write at any time).
    let reader: Box<dyn SerialPort> = serial
        .try_clone()
        .map_err(|e| io::Error::other(format!("could not clone the port handle: {e}")))?;
    let writer: Arc<Mutex<Box<dyn SerialPort>>> = Arc::new(Mutex::new(serial));

    let clients: Arc<Mutex<Vec<TcpStream>>> = Arc::new(Mutex::new(Vec::new()));

    // Port -> every connected client.
    {
        let clients = clients.clone();
        let mut reader = reader;
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => {
                        // Sleep rather than spin: the 200ms timeout bounds
                        // only the `TimedOut` branch, so a backend that
                        // returns `Ok(0)` immediately (a pty stand-in, a
                        // USB adapter being unplugged) would busy-spin this
                        // thread at 100% CPU. That matters more here than
                        // anywhere: this is the loopback rig used to
                        // *measure* the byte path, and a core pinned by the
                        // measuring tool corrupts the measurement.
                        std::thread::sleep(Duration::from_millis(10));
                        continue;
                    }
                    Ok(n) => {
                        let mut cs = clients.lock().expect("client list mutex poisoned");
                        cs.retain_mut(|c| c.write_all(&buf[..n]).is_ok());
                    }
                    Err(e) if e.kind() == io::ErrorKind::TimedOut => continue,
                    Err(e) => {
                        eprintln!("serialbridge: serial: read error, stopping: {e}");
                        return;
                    }
                }
            }
        });
    }

    let listener = TcpListener::bind(("0.0.0.0", port))?;
    eprintln!("serialbridge: serial: bridging {device} <-> 0.0.0.0:{port}");
    for stream in listener.incoming() {
        let stream = match stream {
            Ok(s) => s,
            Err(e) => {
                eprintln!("serialbridge: accept failed: {e}");
                continue;
            }
        };
        let peer = stream.peer_addr().ok();
        // Nagle off. This tool exists to *measure* a byte path, and a
        // serial console's traffic is exactly the small writes Nagle
        // coalesces -- so leaving it on would add up to a round trip of
        // delay to the very latency any observation made through this
        // bridge is trying to characterise. Best-effort: a socket that
        // refuses the option is still perfectly usable, just noisier to
        // measure through.
        if let Err(e) = stream.set_nodelay(true) {
            eprintln!("serialbridge: serial: could not disable Nagle for {peer:?}: {e}");
        }
        eprintln!("serialbridge: serial: client connected from {peer:?}");
        clients
            .lock()
            .expect("client list mutex poisoned")
            .push(stream.try_clone()?);

        let writer = writer.clone();
        std::thread::spawn(move || {
            let mut stream = stream;
            let mut buf = [0u8; 4096];
            loop {
                match stream.read(&mut buf) {
                    Ok(0) => {
                        eprintln!("serialbridge: serial: client {peer:?} closed");
                        return;
                    }
                    Ok(n) => {
                        let mut w = writer.lock().expect("serial writer mutex poisoned");
                        if let Err(e) = w.write_all(&buf[..n]) {
                            eprintln!("serialbridge: serial: write to port failed: {e}");
                            return;
                        }
                    }
                    Err(e) => {
                        eprintln!("serialbridge: serial: client {peer:?} read error: {e}");
                        return;
                    }
                }
            }
        });
    }
    Ok(())
}
