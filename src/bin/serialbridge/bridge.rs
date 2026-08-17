//! `loopback` mode: a TCP listener that echoes every byte back to
//! whichever client sent it. The smallest possible thing that proves a
//! byte path works with no hardware and no second party involved at all.
//!
//! Accepts multiple connections, sequentially -- each is handled to
//! completion by its own thread, so a slow or silent client on one
//! connection cannot block a later one from being accepted.

use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};

pub fn run_loopback(port: u16) -> io::Result<()> {
    let listener = TcpListener::bind(("0.0.0.0", port))?;
    eprintln!("serialbridge: loopback listening on 0.0.0.0:{port}");
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                std::thread::spawn(move || {
                    if let Err(e) = echo(stream) {
                        eprintln!("serialbridge: loopback connection ended: {e}");
                    }
                });
            }
            Err(e) => eprintln!("serialbridge: accept failed: {e}"),
        }
    }
    Ok(())
}

fn echo(mut stream: TcpStream) -> io::Result<()> {
    let peer = stream.peer_addr().ok();
    // Nagle off, and it matters most here: loopback exists to measure the
    // byte path with nothing else in the way, and an echo of a single
    // keystroke is precisely the small write Nagle delays. Leaving it on
    // would build a round trip of delay into the baseline every other
    // latency observation is compared against. Best-effort -- a socket
    // that refuses the option still echoes correctly.
    if let Err(e) = stream.set_nodelay(true) {
        eprintln!("serialbridge: loopback: could not disable Nagle for {peer:?}: {e}");
    }
    eprintln!("serialbridge: loopback: connection from {peer:?}");
    let mut buf = [0u8; 4096];
    loop {
        let n = stream.read(&mut buf)?;
        if n == 0 {
            eprintln!("serialbridge: loopback: {peer:?} closed");
            return Ok(());
        }
        stream.write_all(&buf[..n])?;
    }
}
