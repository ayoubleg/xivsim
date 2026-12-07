//! Reads and decompresses every entry of the archive named by `XPK_READ_ALL` (nothing happens when it is unset):
//! `XPK_READ_ALL=dist/dsr.xpk cargo test -p xivsim-pack --test xpk_read_all -- --nocapture`.
//! The decoder is `ruzstd`, the same crate the browser build runs, so an entry refused here (window size, checksum)
//! is refused there (archives built at zstd level 19 use an 8 MiB window).

#[test]
fn every_entry_of_the_named_archive_decodes() {
    let Ok(file) = std::env::var("XPK_READ_ALL") else { return };
    let a = xivsim_pack::xpk::Archive::open_path(std::path::Path::new(&file)).expect("open");
    let names: Vec<String> = a.dir.entries.iter().map(|e| e.name.clone()).collect();
    let mut bytes = 0u64;
    // largest window the frames announce (frame header: magic, descriptor, then the window byte unless single-segment)
    let mut max_window = 0u32;
    let raw_file = std::fs::read(&file).expect("read");
    for e in a.dir.entries.iter().filter(|e| e.method == xivsim_pack::xpk::METHOD_ZSTD) {
        let s = e.data_start() as usize;
        let f = &raw_file[s..s + 6];
        let single = f[4] & 0x20 != 0;
        let window = if single { 64 - (e.size.max(1) - 1).leading_zeros() } else { 10 + (f[5] >> 3) as u32 };
        max_window = max_window.max(window);
    }
    println!("largest window announced: 2^{max_window} bytes");
    for n in &names {
        bytes += a.read(n).unwrap_or_else(|e| panic!("{n}: {e}")).len() as u64;
    }
    println!("{file}: {} entries, {bytes} bytes decoded, none refused", names.len());
}
