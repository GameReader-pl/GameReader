use std::path::PathBuf;

use clap::Parser;

#[derive(Debug, Parser)]
#[command(
    about = "Print subtitles from a game hook DLL without a GameReader voice pack.",
    version
)]
pub(crate) struct Args {
    /// PID of the running game (not its launcher).
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
    pub(crate) pid: u32,
    /// Built game plugin DLL; copied to a GUID directory before loading.
    #[arg(long, value_name = "DLL")]
    pub(crate) plugin: PathBuf,
    /// Hook machinery root containing runtime/ and injectors/.
    #[arg(long, value_name = "DIR", default_value_os_t = default_resources())]
    pub(crate) resources: PathBuf,
}

fn default_resources() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/hook-resources/hook")
}
