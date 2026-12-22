use std::io::{self, BufRead};

use tokio::sync::mpsc::{self, UnboundedReceiver};

pub(crate) fn commands() -> io::Result<UnboundedReceiver<String>> {
    let (tx, rx) = mpsc::unbounded_channel();
    // A dedicated thread can wait on console stdin without keeping Tokio's blocking pool
    // alive after Ctrl+C. EOF also works for scripted/redirected execution.
    std::thread::Builder::new()
        .name("hook-console-input".into())
        .spawn(move || {
            for line in io::stdin().lock().lines() {
                match line {
                    Ok(line) => {
                        if tx.send(line).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        })?;
    Ok(rx)
}
