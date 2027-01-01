//! Local shell: run a command or an interactive shell in a local pseudo
//! terminal (the equivalent of SecureCRT's "Connect Local Shell").
//!
//! Supported on Windows (ConPTY), macOS and Linux; not available on Android.

#[cfg(not(target_os = "android"))]
pub(crate) fn run(command: Option<String>, cols: u16, rows: u16) -> anyhow::Result<i32> {
    use std::io::{Read, Write};
    use std::sync::{Arc, Mutex};

    use anyhow::Context;
    use portable_pty::{native_pty_system, PtySize};

    let pty_system = native_pty_system();
    let pair = pty_system
        .openpty(PtySize {
            rows: rows.max(1),
            cols: cols.max(1),
            pixel_width: 0,
            pixel_height: 0,
        })
        .context("failed to open a local pseudo terminal")?;
    let builder = shell_command(command.as_deref());
    let mut child = pair
        .slave
        .spawn_command(builder)
        .context("failed to spawn the local shell")?;
    drop(pair.slave);
    let master = pair.master;
    let mut reader = master
        .try_clone_reader()
        .context("failed to clone the terminal reader")?;
    let writer: Arc<Mutex<Option<Box<dyn Write + Send>>>> = Arc::new(Mutex::new(Some(
        master
            .take_writer()
            .context("failed to take the terminal writer")?,
    )));

    let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
    // ConPTY asks the terminal for a cursor position report (ESC[6n) and waits
    // for the answer; real terminals reply automatically, so we do the same.
    let dsr_writer = Arc::clone(&writer);
    let output_thread = std::thread::spawn(move || {
        let mut stdout = std::io::stdout();
        let mut buffer = [0u8; 8192];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let chunk = &buffer[..n];
                    if chunk.windows(4).any(|window| window == b"\x1b[6n") {
                        if let Ok(mut guard) = dsr_writer.lock() {
                            if let Some(terminal) = guard.as_mut() {
                                let _ = terminal.write_all(b"\x1b[1;1R");
                                let _ = terminal.flush();
                            }
                        }
                    }
                    let _ = stdout.write_all(chunk);
                    let _ = stdout.flush();
                }
            }
        }
        let _ = done_tx.send(());
    });

    let input_writer = Arc::clone(&writer);
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin();
        let mut buffer = [0u8; 4096];
        loop {
            match stdin.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let Ok(mut guard) = input_writer.lock() else {
                        break;
                    };
                    let Some(terminal) = guard.as_mut() else {
                        break;
                    };
                    if terminal.write_all(&buffer[..n]).is_err() {
                        break;
                    }
                    let _ = terminal.flush();
                }
            }
        }
    });
    let status = child.wait().context("failed to wait for the local shell")?;
    // Close the PTY writer so the output thread sees EOF even when the stdin
    // thread is still blocked on a console that never closes.
    if let Ok(mut guard) = writer.lock() {
        *guard = None;
    }
    let _ = done_rx.recv_timeout(std::time::Duration::from_millis(800));
    // portable-pty's ConPTY drop waits for its output pump, which is kept
    // open by the detached reader on Windows; let process exit clean it up.
    std::mem::forget(master);
    std::mem::forget(output_thread);
    Ok(status.exit_code() as i32)
}

#[cfg(not(target_os = "android"))]
fn shell_command(command: Option<&str>) -> portable_pty::CommandBuilder {
    use portable_pty::CommandBuilder;

    if cfg!(windows) {
        let mut builder = CommandBuilder::new("cmd.exe");
        match command {
            Some(command) => {
                builder.arg("/C");
                builder.arg(command);
            }
            None => {
                builder.arg("/Q");
            }
        }
        return builder;
    }
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_owned());
    let mut builder = CommandBuilder::new(shell);
    if let Some(command) = command {
        builder.arg("-lc");
        builder.arg(command);
    } else {
        builder.arg("-l");
    }
    builder
}

#[cfg(target_os = "android")]
pub(crate) fn run(_command: Option<String>, _cols: u16, _rows: u16) -> anyhow::Result<i32> {
    anyhow::bail!("local shell is not available in the Android build")
}
