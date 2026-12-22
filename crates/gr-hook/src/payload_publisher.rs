use std::fmt::Debug;
use std::io;
use std::path::{Path, PathBuf};

/// Makes a hook payload shipped with the app (runtime DLL, injector) loadable by processes
/// outside this app — the game the runtime is injected into, and an elevated injector.
///
/// Where the app's own files live is an installation concern the hook must not know about.
/// A classic install keeps them somewhere every process of the user can read, so the files
/// are used where they are. A Microsoft Store (MSIX) install cannot: its install directory
/// under `WindowsApps` is readable only by processes running with the package's identity,
/// and files it writes under `AppData` are redirected into a package-private location the
/// game cannot see. The composition root picks the implementation that fits the install.
pub trait PayloadPublisher: Debug + Send + Sync {
    /// Returns a path to the same bytes as `source` that a process outside the app can open.
    ///
    /// Repeated calls for unchanged content must return the same path, and the file name
    /// must stay the source's: a resident runtime keeps its file mapped (and so locked) for
    /// the life of the game process, and the injector recognises it by module file name.
    fn publish(&self, source: &Path) -> io::Result<PathBuf>;
}
