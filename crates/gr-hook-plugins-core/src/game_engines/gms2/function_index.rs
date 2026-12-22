//! YYC x64 function-name lookup for GameMaker Studio 2 games that retain GML names.
//!
//! The PE exception table locates the function containing a return address. A
//! RIP-relative name reference near that function's prolog supplies its GML name.

use crate::{HookError, PluginHost};

/// Function ranges and GML name lookup for a loaded GameMaker YYC x64 image.
#[derive(Debug)]
pub struct GameMakerFunctionIndex {
    module_base: usize,
    functions: Vec<(u32, u32)>,
}

impl GameMakerFunctionIndex {
    /// Reads the image's PE32+ exception table; returns an error for an unsupported layout.
    pub fn load(host: &PluginHost, module_base: usize) -> Result<Self, HookError> {
        let dos = host.read_bytes(module_base, 0x40)?;
        if dos.get(..2) != Some(&b"MZ"[..]) {
            return Err(HookError::not_found("GameMaker PE header missing"));
        }
        let pe_offset = u32::from_le_bytes(dos[0x3c..0x40].try_into().unwrap()) as usize;
        if pe_offset > 0x1000 {
            return Err(HookError::not_found("GameMaker PE header invalid"));
        }
        let pe = host.read_bytes(module_base + pe_offset, 0xb0)?;
        if pe.get(..4) != Some(&b"PE\0\0"[..]) || pe.get(0x18..0x1a) != Some(&[0x0b, 0x02][..]) {
            return Err(HookError::not_found("GameMaker image is not PE32+"));
        }
        // PE32+ optional header begins at +0x18; exception directory is entry 3.
        let directory = 0x18 + 0x70 + 3 * 8;
        let rva = u32::from_le_bytes(pe[directory..directory + 4].try_into().unwrap());
        let size = u32::from_le_bytes(pe[directory + 4..directory + 8].try_into().unwrap());
        if rva == 0 || size == 0 || size > 4 * 1024 * 1024 || size % 12 != 0 {
            return Err(HookError::not_found(
                "GameMaker exception function table invalid",
            ));
        }
        let table = host.read_bytes(module_base + rva as usize, size as usize)?;
        let functions = table
            .as_chunks::<12>()
            .0
            .iter()
            .filter_map(|entry| {
                let begin = u32::from_le_bytes(entry[..4].try_into().ok()?);
                let end = u32::from_le_bytes(entry[4..8].try_into().ok()?);
                (begin < end).then_some((begin, end))
            })
            .collect::<Vec<_>>();
        if functions.is_empty() || !functions.windows(2).all(|pair| pair[0].0 < pair[1].0) {
            return Err(HookError::not_found(
                "GameMaker exception function table unsorted",
            ));
        }
        Ok(Self {
            module_base,
            functions,
        })
    }

    /// Returns the start RVA of the function containing a caller's return RVA.
    pub fn function_start(&self, return_rva: u32) -> Option<u32> {
        let index = self
            .functions
            .partition_point(|&(begin, _)| begin <= return_rva)
            .checked_sub(1)?;
        let &(begin, end) = self.functions.get(index)?;
        (return_rva < end).then_some(begin)
    }

    /// Finds exactly one function with the given retained GML name.
    /// Returns `None` when the name is absent or ambiguous.
    pub fn find_unique_function_named(&self, host: &PluginHost, name: &str) -> Option<u32> {
        let mut matches = self.functions.iter().filter_map(|&(begin, _)| {
            (self.function_name(host, begin).as_deref() == Some(name)).then_some(begin)
        });
        let begin = matches.next()?;
        matches.next().is_none().then_some(begin)
    }

    /// Reads a retained `gml_Object_*` or `gml_Script_*` name from a YYC prolog.
    /// Returns `None` if this game's compiler layout does not expose one there.
    pub fn function_name(&self, host: &PluginHost, begin: u32) -> Option<String> {
        let index = self
            .functions
            .binary_search_by_key(&begin, |&(start, _)| start)
            .ok()?;
        let end = self.functions[index].1;
        let len = (end - begin).min(160) as usize;
        let prolog = host
            .read_bytes(self.module_base + begin as usize, len)
            .ok()?;
        let mut script_name = None;
        for (offset, bytes) in prolog.windows(7).enumerate() {
            if bytes[..3] != [0x48, 0x8d, 0x05] {
                continue;
            }
            let displacement = i32::from_le_bytes(bytes[3..7].try_into().ok()?);
            let instruction_end = self.module_base.checked_add(begin as usize + offset + 7)?;
            let Some(name_address) = instruction_end.checked_add_signed(displacement as isize)
            else {
                continue;
            };
            let Ok(name_bytes) = host.read_bytes(name_address, 96) else {
                continue;
            };
            let Some(nul) = name_bytes.iter().position(|&byte| byte == 0) else {
                continue;
            };
            let Ok(name) = std::str::from_utf8(&name_bytes[..nul]) else {
                continue;
            };
            if name.starts_with("gml_Object_") {
                return Some(name.to_owned());
            }
            if name.starts_with("gml_Script_") && script_name.is_none() {
                script_name = Some(name.to_owned());
            }
        }
        script_name
    }
}
