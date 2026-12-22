//! Reading managed objects in place, from inside a detour.
//!
//! Detour arguments are live references the JIT'd caller holds on its stack, so their
//! fields are read directly — no Mono call, no allocation on the game thread.

use core::mem::size_of;

/// Upper bound on a string we are willing to decode. Subtitles are far shorter; anything
/// bigger means the pointer is not a `System.String`.
const MAX_STRING_CHARS: usize = 1 << 16;

/// `MonoString` = `MonoObject` header (vtable + sync pointers), `int32 length`, UTF-16 chars.
/// Identical in the legacy `mono.dll` and MonoBleedingEdge.
const STRING_LENGTH_OFFSET: usize = 2 * size_of::<usize>();
const STRING_CHARS_OFFSET: usize = STRING_LENGTH_OFFSET + size_of::<i32>();

/// A non-null reference to a managed object in this process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MonoObject(usize);

impl MonoObject {
    /// Wrap a raw reference; `None` for `null`.
    pub fn from_address(address: usize) -> Option<Self> {
        (address != 0).then_some(Self(address))
    }

    /// The object's address.
    pub fn address(self) -> usize {
        self.0
    }

    /// The object referenced by the field at `offset` (from
    /// [`super::MonoClass::field_offset`]), if not `null`.
    ///
    /// # Safety
    ///
    /// `self` must be a live object whose class has a reference field at `offset`.
    pub unsafe fn field_object(self, offset: usize) -> Option<MonoObject> {
        // SAFETY: guaranteed by the caller.
        Self::from_address(unsafe { ((self.0 + offset) as *const usize).read_unaligned() })
    }

    /// The `System.String` field at `offset`, decoded; `None` when `null` or implausible.
    ///
    /// # Safety
    ///
    /// As [`MonoObject::field_object`], for a `string` field.
    pub unsafe fn field_string(self, offset: usize) -> Option<String> {
        // SAFETY: guaranteed by the caller.
        unsafe { self.field_object(offset)?.as_string() }
    }

    /// Decode this object as a `System.String`.
    ///
    /// # Safety
    ///
    /// `self` must be a live `System.String`.
    pub unsafe fn as_string(self) -> Option<String> {
        // SAFETY: a MonoString carries its length at this offset.
        let length = unsafe { ((self.0 + STRING_LENGTH_OFFSET) as *const i32).read_unaligned() };
        let length = usize::try_from(length)
            .ok()
            .filter(|&n| n <= MAX_STRING_CHARS)?;
        // SAFETY: the string's `length` UTF-16 units follow the length field.
        let chars = unsafe {
            core::slice::from_raw_parts((self.0 + STRING_CHARS_OFFSET) as *const u16, length)
        };
        Some(String::from_utf16_lossy(chars))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A `MonoString` image in a `usize`-aligned buffer, as the GC lays it out.
    pub(crate) fn mono_string(text: &str) -> Vec<usize> {
        let units: Vec<u16> = text.encode_utf16().collect();
        let mut bytes = vec![0u8; STRING_CHARS_OFFSET + units.len() * 2];
        bytes[STRING_LENGTH_OFFSET..STRING_CHARS_OFFSET]
            .copy_from_slice(&(units.len() as i32).to_ne_bytes());
        for (i, unit) in units.iter().enumerate() {
            let at = STRING_CHARS_OFFSET + i * 2;
            bytes[at..at + 2].copy_from_slice(&unit.to_ne_bytes());
        }
        let mut words = vec![0usize; bytes.len().div_ceil(size_of::<usize>())];
        // SAFETY: `words` has at least `bytes.len()` bytes.
        unsafe {
            core::ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                words.as_mut_ptr() as *mut u8,
                bytes.len(),
            )
        };
        words
    }

    #[test]
    fn null_is_no_object() {
        assert_eq!(MonoObject::from_address(0), None);
        assert_eq!(
            MonoObject::from_address(8).map(MonoObject::address),
            Some(8)
        );
    }

    #[test]
    fn reads_a_string_field_through_an_object() {
        let string = mono_string("Zażółć gęślą jaźń");
        let object = [0usize, 0, string.as_ptr() as usize];
        let object = MonoObject::from_address(object.as_ptr() as usize).unwrap();

        let text = unsafe { object.field_string(2 * size_of::<usize>()) };
        assert_eq!(text.as_deref(), Some("Zażółć gęślą jaźń"));
    }

    #[test]
    fn null_field_and_empty_string() {
        let empty = mono_string("");
        let object = [0usize, 0, 0, empty.as_ptr() as usize];
        let object = MonoObject::from_address(object.as_ptr() as usize).unwrap();

        assert_eq!(unsafe { object.field_string(2 * size_of::<usize>()) }, None);
        assert_eq!(
            unsafe { object.field_string(3 * size_of::<usize>()) }.as_deref(),
            Some("")
        );
    }

    #[test]
    fn implausible_length_is_rejected() {
        let mut string = mono_string("x");
        let negative = (-1i32).to_ne_bytes();
        // SAFETY: the buffer covers the length field.
        unsafe {
            core::ptr::copy_nonoverlapping(
                negative.as_ptr(),
                (string.as_mut_ptr() as *mut u8).add(STRING_LENGTH_OFFSET),
                4,
            )
        };
        let object = MonoObject::from_address(string.as_ptr() as usize).unwrap();
        assert_eq!(unsafe { object.as_string() }, None);
    }
}
