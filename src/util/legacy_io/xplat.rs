use std::{
    fs::{File, OpenOptions},
    path::Path,
};

#[cfg(target_os = "linux")]
pub fn open_blockdev(path: impl AsRef<Path>) -> std::io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;

    use libc::O_DIRECT;

    let mut opts = OpenOptions::new();
    opts.write(true).read(true).custom_flags(O_DIRECT);

    opts.open(path)
}
