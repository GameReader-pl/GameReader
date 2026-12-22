//! Hook sites located by byte signature or pinned to one game build.
//!
//! - [`SignatureSite`] survives updates: a wildcarded AOB that must match exactly one place
//!   in the image (the RVA from the reverse-engineered build only breaks a tie).
//! - [`PinnedSite`] does not: an RVA plus the prologue bytes it was taken from, for code
//!   whose shape is too generic to scan for. It refuses a different build rather than
//!   patching code that merely moved, so use it only as a fallback.

use gr_hook_abi::HookError;

use crate::PluginHost;

/// A hook target found by a byte signature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SignatureSite {
    /// Human-readable name for logs and errors.
    pub label: &'static str,
    /// AOB pattern starting at the hook target (`??` wildcards), long enough to be unique.
    pub signature: &'static str,
    /// RVA in the reverse-engineered build; picks among several matches.
    pub rva_hint: u32,
}

impl SignatureSite {
    /// Absolute address of the single match in the module loaded at `module_base`.
    pub fn resolve(&self, host: &PluginHost, module_base: usize) -> Result<usize, HookError> {
        let hint = module_base + self.rva_hint as usize;
        match host.scan_aob_all(module_base, self.signature).as_slice() {
            [] => Err(HookError::not_found(format!(
                "{} signature not found (unsupported game build)",
                self.label
            ))),
            [only] => Ok(*only),
            many if many.contains(&hint) => Ok(hint),
            many => Err(HookError::not_found(format!(
                "{} signature is ambiguous ({} matches, none at +{:#x})",
                self.label,
                many.len(),
                self.rva_hint
            ))),
        }
    }
}

/// One hook target in a specific game build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PinnedSite {
    /// Human-readable name for logs and errors.
    pub label: &'static str,
    /// Offset from the module base (not from the preferred image base).
    pub rva: u32,
    /// Bytes the reverse-engineered build has at `rva`.
    pub prologue: &'static [u8],
}

impl PinnedSite {
    /// Absolute address of the site in the module loaded at `module_base`, if the bytes
    /// there still match the expected prologue.
    pub fn resolve(&self, host: &PluginHost, module_base: usize) -> Result<usize, HookError> {
        let address = module_base + self.rva as usize;
        let actual = host.read_bytes(address, self.prologue.len())?;
        if actual == self.prologue {
            return Ok(address);
        }
        Err(HookError::not_found(format!(
            "{} prologue mismatch at +{:#x}: expected {}, found {} (unsupported game build)",
            self.label,
            self.rva,
            hex(self.prologue),
            hex(&actual),
        )))
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}
