//! `pair` mode: two TCP listeners, each accepting exactly one connection,
//! with bytes copied between them in both directions once both sides are
//! connected. The userspace equivalent of `socat pty,pty` -- a virtual
//! null-modem cable made of two sockets instead of two device nodes.
//!
//! This is the mode that actually closes the byte-path testing gap this
//! tool exists for: point one `serial+tcp://` client at side A and a
//! second client (or a plain TCP test harness) at side B, and bytes
//! genuinely cross between two independent endpoints with nothing
//! but this process in between.
//!
//! # Why one connection per side, not many
//!
//! A null-modem cable has exactly two ends. Accepting more than one
//! connection per side would raise the question of which one gets the
//! other side's bytes, with no good answer -- so each listener accepts
//! once, then stops accepting (a fresh run is required for a fresh pair).

use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;

pub fn run_pair(port_a: u16, port_b: u16) -> io::Result<()> {
    // A relation between two flags, so it is checked here rather than as a
    // clap attribute (clap validates a field's shape, this validates
    // how fields relate). Without it the two binds race and the second one
    // fails with the OS's own "address already in use" -- which names
    // neither flag and reads like the port is occupied by another program,
    // sending the user to look for a process that does not exist.
    if port_a == port_b {
        return Err(io::Error::other(format!(
            "--a and --b are both {port_a}, but a pair needs two distinct \
             ports: they are the two ends of one cable, and one socket \
             cannot be both"
        )));
    }

    let listener_a = TcpListener::bind(("0.0.0.0", port_a))?;
    let listener_b = TcpListener::bind(("0.0.0.0", port_b))?;
    eprintln!(
        "serialbridge: pair listening on 0.0.0.0:{port_a} (A) and 0.0.0.0:{port_b} (B), \
         waiting for one connection on each"
    );

    // Accept both sides concurrently -- a client dialling B should not
    // have to wait for A to connect first, and vice versa.
    let handle_a = thread::spawn(move || listener_a.accept());
    let (stream_b, peer_b) = listener_b.accept()?;
    let (stream_a, peer_a) = handle_a
        .join()
        .map_err(|_| io::Error::other("accept thread for side A panicked"))??;

    eprintln!("serialbridge: pair: A connected from {peer_a}, B connected from {peer_b}");

    // Nagle off on both ends. This mode is the loopback rig used to
    // measure the byte path, so any delay it adds is indistinguishable
    // from delay in whatever is being measured through it -- and a serial
    // console's small writes are exactly what Nagle holds back.
    // Best-effort on each: a socket that refuses the option still works.
    for (name, sock) in [("A", &stream_a), ("B", &stream_b)] {
        if let Err(e) = sock.set_nodelay(true) {
            eprintln!("serialbridge: pair: could not disable Nagle on side {name}: {e}");
        }
    }

    let a_to_b = stream_a.try_clone()?;
    let b_from_a = stream_b.try_clone()?;
    let forward_a_to_b = thread::spawn(move || copy_until_closed("A->B", stream_a, b_from_a));
    let forward_b_to_a = thread::spawn(move || copy_until_closed("B->A", stream_b, a_to_b));

    let _ = forward_a_to_b.join();
    let _ = forward_b_to_a.join();
    eprintln!("serialbridge: pair: both directions closed, exiting");
    Ok(())
}

/// Reads from `src` until it closes or errors, writing every byte read to
/// `dst`. Named by direction (`"A->B"`) purely for the log line -- there
/// is nothing direction-specific about the copy itself.
fn copy_until_closed(direction: &str, mut src: TcpStream, mut dst: TcpStream) {
    let mut buf = [0u8; 4096];
    loop {
        let n = match src.read(&mut buf) {
            Ok(0) => {
                eprintln!("serialbridge: pair: {direction}: source closed");
                let _ = dst.shutdown(std::net::Shutdown::Write);
                return;
            }
            Ok(n) => n,
            Err(e) => {
                eprintln!("serialbridge: pair: {direction}: read error: {e}");
                let _ = dst.shutdown(std::net::Shutdown::Write);
                return;
            }
        };
        if let Err(e) = dst.write_all(&buf[..n]) {
            eprintln!("serialbridge: pair: {direction}: write error: {e}");
            return;
        }
    }
}
