//! Give scan allocations back to the OS.
//!
//! Usage scans build large temporary graphs, drop them, and keep only the
//! rollup in SQLite. The process heap keeps those freed pages anyway, so the
//! working set stays at the high-water mark. Compacting decommits the free
//! ranges once the scan structs are gone.

/// Release heap pages that usage scans have already freed.
pub fn release_unused_pages() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Memory::{GetProcessHeap, HeapCompact};

        HeapCompact(GetProcessHeap(), 0);
    }
    // glibc holds free arenas until asked. musl already returns large chunks.
    #[cfg(all(not(windows), not(target_env = "musl")))]
    unsafe {
        libc::malloc_trim(0);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn release_unused_pages_survives_a_freed_buffer() {
        let buffer = vec![1u8; 2 * 1024 * 1024];
        drop(buffer);
        super::release_unused_pages();
    }
}
