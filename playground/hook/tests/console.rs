#![cfg(windows)]

use std::process::Stdio;
use std::time::Duration;

use gr_hook_ipc::{pipe_name, HookMessage, LogLevel};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient};

const TIMEOUT: Duration = Duration::from_secs(10);

async fn connect() -> BufReader<NamedPipeClient> {
    tokio::time::timeout(TIMEOUT, async {
        loop {
            match ClientOptions::new().open(pipe_name(std::process::id())) {
                Ok(client) => return BufReader::new(client),
                Err(error) if matches!(error.raw_os_error(), Some(2 | 231)) => {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                Err(error) => panic!("open pipe: {error}"),
            }
        }
    })
    .await
    .expect("CLI creates pipe")
}

async fn read_init(client: &mut BufReader<NamedPipeClient>) -> String {
    let mut init = String::new();
    tokio::time::timeout(TIMEOUT, client.read_line(&mut init))
        .await
        .unwrap()
        .unwrap();
    match HookMessage::decode_line(&init).unwrap() {
        HookMessage::Init {
            plugin_dll_path, ..
        } => plugin_dll_path,
        message => panic!("unexpected message: {message:?}"),
    }
}

async fn send(client: &mut BufReader<NamedPipeClient>, message: HookMessage) {
    client
        .get_mut()
        .write_all(message.encode_line().unwrap().as_bytes())
        .await
        .unwrap();
}

#[tokio::test]
async fn console_captures_subtitles_and_reattaches_without_replacing_the_snapshot() {
    let temp = tempfile::tempdir().unwrap();
    let plugin = temp.path().join("built.dll");
    let mut pe = vec![0; 256];
    pe[..2].copy_from_slice(b"MZ");
    pe[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
    pe[0x80..0x84].copy_from_slice(b"PE\0\0");
    let machine = if cfg!(target_arch = "x86") {
        0x14cu16
    } else {
        0x8664u16
    };
    pe[0x84..0x86].copy_from_slice(&machine.to_le_bytes());
    std::fs::write(&plugin, pe).unwrap();
    let arch = if cfg!(target_arch = "x86") {
        "x86"
    } else {
        "x64"
    };
    for (folder, file) in [
        ("runtime", format!("gr_hook_runtime_{arch}.dll")),
        ("injectors", format!("gr_hook_injector_{arch}.exe")),
    ] {
        std::fs::create_dir(temp.path().join(folder)).unwrap();
        std::fs::write(temp.path().join(folder).join(file), []).unwrap();
    }
    // A fake resident runtime answers the reattach probe. No injector or DLL is executed.
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_hook-playground"))
        .args(["--pid", &std::process::id().to_string(), "--plugin"])
        .arg(&plugin)
        .arg("--resources")
        .arg(temp.path())
        .env("RUST_LOG", "info")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut stderr = child.stderr.take().unwrap();
    let diagnostics = tokio::spawn(async move {
        let mut text = String::new();
        stderr.read_to_string(&mut text).await.unwrap();
        text
    });
    let mut client = connect().await;
    let snapshot = read_init(&mut client).await;
    assert_ne!(std::path::Path::new(&snapshot), plugin);
    send(&mut client, HookMessage::Ready).await;
    send(
        &mut client,
        HookMessage::Log {
            level: LogLevel::Warn,
            message: "fixture diagnostic".into(),
        },
    )
    .await;
    let subtitle = HookMessage::Subtitle {
        text: "Zażółć gęślą jaźń.".into(),
        confidence: 1.0,
        game: None,
        timestamp_ms: None,
    };
    send(&mut client, subtitle.clone()).await;
    assert_eq!(
        tokio::time::timeout(TIMEOUT, stdout.next_line())
            .await
            .unwrap()
            .unwrap()
            .unwrap(),
        "Zażółć gęślą jaźń."
    );
    stdin.write_all(b"stop\n").await.unwrap();
    let mut byte = [0];
    assert_eq!(
        tokio::time::timeout(TIMEOUT, client.read(&mut byte))
            .await
            .unwrap()
            .unwrap(),
        0
    );
    drop(client);
    stdin.write_all(b"start\n").await.unwrap();
    let mut client = connect().await;
    assert_eq!(read_init(&mut client).await, snapshot);
    for _ in 0..2 {
        send(&mut client, subtitle.clone()).await;
        assert_eq!(
            tokio::time::timeout(TIMEOUT, stdout.next_line())
                .await
                .unwrap()
                .unwrap()
                .unwrap(),
            "Zażółć gęślą jaźń."
        );
    }
    stdin.write_all(b"quit\n").await.unwrap();
    assert!(tokio::time::timeout(TIMEOUT, child.wait())
        .await
        .unwrap()
        .unwrap()
        .success());
    let diagnostics = diagnostics.await.unwrap();
    assert!(diagnostics.contains("fixture diagnostic"), "{diagnostics}");
    assert!(diagnostics.contains("hook runtime ready"), "{diagnostics}");
    assert!(!diagnostics.contains("Zażółć gęślą jaźń."));
    // The fixture never loads the snapshot, so it is safe to remove our own copy now.
    std::fs::remove_file(&snapshot).unwrap();
    std::fs::remove_dir(std::path::Path::new(&snapshot).parent().unwrap()).unwrap();
}
