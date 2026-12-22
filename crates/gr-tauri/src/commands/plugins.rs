//! Hook-plugin arch mapping shared by the session command. The standalone
//! global-plugin install/import commands were removed when voice packs became
//! self-containing (a pack embeds its HOOK `plugin.dll` directly).

use gr_core::PluginArch;
use gr_hook::HookArch;

/// Map a stored [`PluginArch`] to the runner's [`HookArch`].
pub fn to_hook_arch(arch: PluginArch) -> HookArch {
    match arch {
        PluginArch::X64 => HookArch::X64,
        PluginArch::X86 => HookArch::X86,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_both_arches() {
        assert_eq!(to_hook_arch(PluginArch::X64), HookArch::X64);
        assert_eq!(to_hook_arch(PluginArch::X86), HookArch::X86);
    }
}
