//! `serialbridge` -- serial over TCP.
//!
//! Three modes, smallest first:
//!
//! - `loopback` -- listen on a TCP port, echo everything back. No
//!   hardware, no serial concept at all. Proves the byte path and the
//!   reader/writer plumbing on their own.
//! - `pair` -- two TCP listeners; bytes written to one appear on the
//!   other. The userspace equivalent of `socat pty,pty`: two independent
//!   sessions (or a session and a test client) can exchange bytes with
//!   nothing between them but this process.
//! - `serial` -- bridge a real COM/tty port to a TCP listener, once
//!   hardware exists. Gated behind the `serial` feature (on by default)
//!   so the other two modes -- and the whole tool -- build with no
//!   `serialport` dependency and no driver present.
//!
//! # Why this exists
//!
//! A userspace program cannot create a Windows COM port (that needs a
//! signed kernel driver, which is what `com0com` is), so a serial
//! client's `serialport::SerialPort::open` cannot be satisfied by
//! anything this tool creates directly. What this tool *can* do is give
//! that client something else to open: a `serial+tcp://` URI pointed at
//! `loopback` or one end of a `pair`, which is a real byte round-trip,
//! even though it is a socket rather than a device underneath.
//!
//! # What this proves, and what it cannot
//!
//! A TCP socket has no line discipline. `loopback` and `pair` exercise
//! the byte path, framing, and session lifecycle -- genuinely and fully.
//! They cannot exercise baud rate, parity, stop bits or flow control,
//! because nothing on a TCP socket corresponds to any of those. Do not
//! read a clean run through this tool as evidence those settings work
//! against real hardware.

// The loopback and pair servers are the library's `testing` module; this
// file is their command line, plus the real-port `serial` mode.
use coqui_serial::testing::{run_loopback, run_pair};

#[cfg(feature = "serial")]
mod serial;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "serialbridge",
    about = "Serial over TCP: bridge, loopback, or pair"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Listen on a TCP port and echo every byte back to whoever sent it.
    /// No hardware, no serial concept -- proves the byte path alone.
    Loopback {
        /// TCP port to listen on, on all interfaces (0.0.0.0).
        #[arg(long, default_value_t = 7000)]
        port: u16,
    },
    /// Listen on two TCP ports; bytes written to one appear on the other,
    /// in both directions. The `socat pty,pty` equivalent, entirely in
    /// userspace -- two independent clients (e.g. two serial-over-TCP
    /// sessions, or one session and a test harness) exchange bytes with
    /// this process as the only thing between them.
    Pair {
        /// TCP port for side A.
        #[arg(long, default_value_t = 7001)]
        a: u16,
        /// TCP port for side B.
        #[arg(long, default_value_t = 7002)]
        b: u16,
    },
    /// Bridge a real serial port to a TCP listener: bytes from the port
    /// go to every connected TCP client, bytes from a TCP client go to
    /// the port. Requires actual hardware (or a locally-visible virtual
    /// port) to be useful; the tool builds without this feature enabled
    /// so the other two modes never depend on `serialport` or any driver
    /// being present.
    #[cfg(feature = "serial")]
    Serial {
        /// Device path: `COM3` on Windows, `/dev/ttyUSB0` etc. on POSIX.
        #[arg(long)]
        device: String,
        /// TCP port to listen on for the bridged byte stream.
        #[arg(long, default_value_t = 7003)]
        port: u16,
        #[arg(long, default_value_t = 115_200)]
        baud: u32,
    },
}

fn main() {
    let cli = Cli::parse();
    let result = match cli.command {
        Command::Loopback { port } => {
            eprintln!("serialbridge: loopback listening on 0.0.0.0:{port}");
            run_loopback(port)
        }
        Command::Pair { a, b } => {
            eprintln!("serialbridge: pair on 0.0.0.0:{a} (A) and 0.0.0.0:{b} (B)");
            run_pair(a, b)
        }
        #[cfg(feature = "serial")]
        Command::Serial { device, port, baud } => serial::run_serial(&device, port, baud),
    };
    if let Err(e) = result {
        eprintln!("serialbridge: {e}");
        std::process::exit(1);
    }
}
