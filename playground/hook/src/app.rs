use gr_hook::HookConfig;

use crate::args::Args;
use crate::running_hook::RunningHook;
use crate::snapshot::Snapshot;
use crate::Result;

pub(crate) async fn run(args: Args) -> Result<()> {
    let snapshot = Snapshot::create(&args.plugin)?;
    let resources = args.resources.canonicalize()
        .map_err(|e| format!("Cannot open hook resources {}: {e}. Run cargo run -p xtask -- build-hook from the repo root.", args.resources.display()))?;
    let config = HookConfig {
        plugin_dll: snapshot.dll,
        arch: snapshot.arch,
        pid: args.pid,
        label: "hook-playground".into(),
        runtime_dir: resources.join("runtime"),
        injector_dir: resources.join("injectors"),
    };
    eprintln!(
        "PID {} | {} | {}",
        config.pid,
        config.arch.as_str(),
        config.plugin_dll.display()
    );
    eprintln!("A game process keeps its FIRST plugin. Restart the game to test a rebuilt DLL.");
    eprintln!("Commands: stop, start (reattach), quit. Ctrl+C exits. Subtitles -> stdout; logs -> stderr.");
    let mut commands = crate::input::commands()?;
    let mut stdin_open = true;
    let mut active = Some(RunningHook::start(config.clone()));
    let interrupt = tokio::signal::ctrl_c();
    tokio::pin!(interrupt);

    loop {
        tokio::select! {
            signal = &mut interrupt => { signal?; break; }
            outcome = async { match active.as_mut() {
                Some(hook) => (&mut hook.task).await,
                None => std::future::pending().await,
            }} => {
                active = None;
                match outcome {
                    Ok(Ok(())) => eprintln!("Hook connection ended (game closed or runtime disconnected)."),
                    Ok(Err(error)) => return Err(error.into()),
                    Err(error) => return Err(error.into()),
                }
                // When the game exits, terminate scripted runs as well.
                break;
            }
            line = commands.recv(), if stdin_open => {
                let Some(line) = line else { stdin_open = false; continue; };
                match line.trim() {
                    "quit" | "exit" | "q" => break,
                    "stop" => {
                        if let Some(mut hook) = active.take() { hook.stop().await; }
                        else { eprintln!("Already disconnected."); }
                    }
                    "start" => {
                        if active.is_none() { active = Some(RunningHook::start(config.clone())); }
                        else { eprintln!("Already connected or connecting."); }
                    }
                    "help" | "?" => eprintln!("stop | start (same plugin) | quit. Restart the game to load a different DLL."),
                    "" => {},
                    other => eprintln!("Unknown command: {other}. Type help."),
                }
            }
        }
    }
    if let Some(mut hook) = active {
        hook.stop().await;
    }
    Ok(())
}
