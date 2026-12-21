//! Handing a password to `sudo` without a terminal prompt.
//!
//! `sudo -A` does not read the password itself. It runs the program named by
//! `SUDO_ASKPASS`, passes it the prompt, and takes whatever that program
//! prints as the password. Here that program is flashburn itself, started
//! through a small wrapper script in a hidden mode ([`helper_main`]). The
//! helper connects to a Unix socket that the parent process listens on
//! ([`AskpassServer`]) and relays the prompt and the answer, so the parent
//! can ask for the password in its own user interface.
//!
//! The socket and the wrapper live in a directory only the user can enter,
//! the parent only answers peers running as the same user, and the password
//! is kept in memory that is wiped when it is dropped ([`Password`]). It is
//! never written to a file, an environment variable, a command line or the
//! log.

use std::{
    fmt,
    io::{Read as _, Write as _},
    os::{
        fd::AsRawFd as _,
        unix::{
            fs::{DirBuilderExt as _, OpenOptionsExt as _, PermissionsExt as _},
            net::{UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

use zeroize::{Zeroize as _, Zeroizing};

/// Longest prompt the server accepts and longest reply the helper accepts,
/// in bytes.
const MAX_MESSAGE: usize = 4096;

/// Longest password that can be typed, in bytes. The buffer is allocated at
/// this size once, so that it never moves and leaves a copy behind.
const MAX_PASSWORD: usize = 1024;

/// First byte of the server's reply: a password follows.
const REPLY_PASSWORD: u8 = b'P';
/// First byte of the server's reply: the user cancelled.
const REPLY_CANCEL: u8 = b'C';

/// How long one side waits for the other on the socket before giving up.
const IO_TIMEOUT: Duration = Duration::from_secs(10);

/// How often the server looks for a new connection or a request to stop.
const POLL_PERIOD: Duration = Duration::from_millis(25);

/// A password being typed or passed along.
///
/// The memory is wiped when the value is dropped. It cannot be cloned or
/// printed: its [`Debug`] output never contains the password.
pub struct Password(Zeroizing<String>);

impl Password {
    /// An empty password.
    pub fn new() -> Self {
        Self(Zeroizing::new(String::with_capacity(MAX_PASSWORD)))
    }

    /// Append a typed character. Characters that would not fit in the
    /// buffer are dropped rather than letting the buffer move.
    pub fn push(&mut self, c: char) {
        if self.0.len() + c.len_utf8() <= self.0.capacity() {
            self.0.push(c);
        }
    }

    /// Remove the last character.
    pub fn pop(&mut self) {
        // `String::pop` leaves the removed bytes in the buffer beyond its
        // length; they are wiped with everything else on drop, because
        // zeroizing covers the whole capacity.
        self.0.pop();
    }

    /// Remove everything.
    pub fn clear(&mut self) {
        self.0.zeroize();
    }

    /// Whether nothing has been typed.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// How many characters have been typed.
    pub fn char_count(&self) -> usize {
        self.0.chars().count()
    }

    /// The password itself, for handing to the program that asked for it.
    fn expose(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

impl Default for Password {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for Password {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Password(<redacted>)")
    }
}

impl PartialEq for Password {
    fn eq(&self, other: &Self) -> bool {
        self.0.as_bytes() == other.0.as_bytes()
    }
}

impl Eq for Password {}

#[cfg(test)]
impl From<&str> for Password {
    fn from(value: &str) -> Self {
        let mut password = Self::new();
        value.chars().for_each(|c| password.push(c));
        password
    }
}

/// What to tell the program that asked for a password.
#[derive(Debug, PartialEq, Eq)]
pub enum AskpassReply {
    /// Here is the password.
    Password(Password),
    /// The user declined; no password will be given.
    Cancel,
}

/// One request for a password, waiting for its answer.
///
/// Dropping it without answering counts as a cancel.
#[derive(Debug)]
pub struct AskpassRequest {
    /// The prompt the asking program wants shown, such as
    /// `[sudo] password for alice:`.
    pub prompt: String,
    reply: mpsc::SyncSender<AskpassReply>,
}

impl AskpassRequest {
    /// Answer the request.
    pub fn answer(self, reply: AskpassReply) {
        // If the asking program has gone away there is nobody to tell.
        self.reply.send(reply).ok();
    }
}

/// Listens for password requests from [`helper_main`] and passes them on.
///
/// Creating one makes a private directory holding a socket and the wrapper
/// script to point `SUDO_ASKPASS` at. Dropping it stops listening and
/// removes the directory.
pub struct AskpassServer {
    dir: PathBuf,
    helper: PathBuf,
    requests: mpsc::Receiver<AskpassRequest>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl fmt::Debug for AskpassServer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AskpassServer")
            .field("dir", &self.dir)
            .finish_non_exhaustive()
    }
}

impl AskpassServer {
    /// Start listening.
    ///
    /// `parent_dir` is where the private directory is created; it should
    /// itself be private to the user. `exe` is the flashburn executable the
    /// wrapper script runs.
    pub fn start(parent_dir: &Path, exe: &Path) -> std::io::Result<Self> {
        let dir = parent_dir.join(format!("askpass-{:016x}", random_u64()));
        std::fs::DirBuilder::new().mode(0o700).create(&dir)?;

        let result = (|| {
            let socket = dir.join("socket");
            let listener = UnixListener::bind(&socket)?;
            std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600))?;
            listener.set_nonblocking(true)?;

            // `SUDO_ASKPASS` has to be a single executable path, so the
            // arguments go into a script.
            let helper = dir.join("askpass");
            let script = format!(
                "#!/bin/sh\nexec {} _askpass --socket {} -- \"$@\"\n",
                shell_words::quote(&exe.to_string_lossy()),
                shell_words::quote(&socket.to_string_lossy()),
            );
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o700)
                .open(&helper)?
                .write_all(script.as_bytes())?;

            Ok::<_, std::io::Error>((listener, helper))
        })();
        let (listener, helper) = match result {
            Ok(parts) => parts,
            Err(e) => {
                std::fs::remove_dir_all(&dir).ok();
                return Err(e);
            }
        };

        let (tx, requests) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let thread = std::thread::Builder::new().name("askpass".into()).spawn({
            let stop = stop.clone();
            move || serve(listener, tx, &stop)
        })?;

        Ok(Self {
            dir,
            helper,
            requests,
            stop,
            thread: Some(thread),
        })
    }

    /// The executable to point `SUDO_ASKPASS` at.
    pub fn helper_path(&self) -> &Path {
        &self.helper
    }

    /// The next password request, if one has come in.
    pub fn try_request(&self) -> Option<AskpassRequest> {
        self.requests.try_recv().ok()
    }
}

impl Drop for AskpassServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            thread.join().ok();
        }
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

/// 64 bits that another user cannot predict, for naming the directory.
fn random_u64() -> u64 {
    use std::hash::{BuildHasher as _, Hasher as _};
    // `RandomState` is seeded from the operating system's random source.
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u32(std::process::id());
    hasher.finish()
}

/// Accept connections until told to stop, one at a time.
fn serve(listener: UnixListener, requests: mpsc::Sender<AskpassRequest>, stop: &AtomicBool) {
    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => {
                if let Err(error) = handle_connection(stream, &requests, stop) {
                    tracing::warn!(%error, "askpass connection failed");
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(POLL_PERIOD);
            }
            Err(error) => {
                tracing::warn!(%error, "askpass listener failed");
                return;
            }
        }
    }
}

/// The user id of the process at the other end of `stream`.
pub fn peer_uid(stream: &UnixStream) -> std::io::Result<u32> {
    let mut cred = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: `cred` and `len` are valid for writes of the sizes passed, and
    // the descriptor is open for the lifetime of `stream`.
    let ret = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut cred).cast(),
            &raw mut len,
        )
    };
    if ret != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(cred.uid)
}

/// Whether a peer running as `peer` may be given the password of the user
/// running as `own`.
fn peer_is_trusted(peer: u32, own: u32) -> bool {
    peer == own
}

/// Serve one helper: read its prompt, ask the user interface, send back the
/// answer.
fn handle_connection(
    mut stream: UnixStream,
    requests: &mpsc::Sender<AskpassRequest>,
    stop: &AtomicBool,
) -> std::io::Result<()> {
    // SAFETY: `geteuid` has no preconditions and cannot fail.
    let own = unsafe { libc::geteuid() };
    let peer = peer_uid(&stream)?;
    if !peer_is_trusted(peer, own) {
        tracing::warn!(peer, own, "refusing askpass connection from another user");
        return Ok(());
    }

    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;

    let mut prompt = Vec::new();
    (&stream)
        .take(MAX_MESSAGE as u64)
        .read_to_end(&mut prompt)?;
    let prompt = String::from_utf8_lossy(&prompt).trim().to_owned();

    let (tx, rx) = mpsc::sync_channel(1);
    if requests.send(AskpassRequest { prompt, reply: tx }).is_err() {
        // Nobody is listening for requests any more.
        return stream.write_all(&[REPLY_CANCEL]);
    }

    // Wait for the user, however long they take, unless the server is being
    // shut down or the request was dropped unanswered.
    let reply = loop {
        match rx.recv_timeout(POLL_PERIOD) {
            Ok(reply) => break reply,
            Err(mpsc::RecvTimeoutError::Timeout) if !stop.load(Ordering::SeqCst) => continue,
            Err(_) => break AskpassReply::Cancel,
        }
    };

    match reply {
        AskpassReply::Password(password) => {
            // One write, from a buffer that is wiped afterwards.
            let mut message = Zeroizing::new(Vec::with_capacity(1 + MAX_PASSWORD));
            message.push(REPLY_PASSWORD);
            message.extend_from_slice(password.expose());
            stream.write_all(&message)
        }
        AskpassReply::Cancel => stream.write_all(&[REPLY_CANCEL]),
    }
}

/// Ask the server listening on `socket` for a password, showing it `prompt`.
/// Returns [`None`] if the user cancelled.
pub fn request_password(
    socket: &Path,
    prompt: &str,
) -> std::io::Result<Option<Zeroizing<Vec<u8>>>> {
    let mut stream = UnixStream::connect(socket)?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    let prompt = prompt.as_bytes();
    stream.write_all(&prompt[..prompt.len().min(MAX_MESSAGE)])?;
    stream.shutdown(std::net::Shutdown::Write)?;

    // The answer can take as long as the user needs, so no read timeout.
    let mut reply = Zeroizing::new(Vec::with_capacity(1 + MAX_PASSWORD));
    (&stream)
        .take((1 + MAX_PASSWORD) as u64)
        .read_to_end(&mut reply)?;
    match reply.first() {
        Some(&REPLY_PASSWORD) => Ok(Some(Zeroizing::new(reply[1..].to_vec()))),
        _ => Ok(None),
    }
}

/// Entry point of the hidden `_askpass` mode that `sudo -A` runs.
///
/// Prints the password and a newline to standard output and returns exit
/// status 0, or prints nothing and returns 1 if there is no password to
/// give. Nothing is logged.
pub fn helper_main(socket: &Path, prompt: &str) -> i32 {
    match request_password(socket, prompt) {
        Ok(Some(password)) => {
            let mut line = Zeroizing::new(Vec::with_capacity(password.len() + 1));
            line.extend_from_slice(&password);
            line.push(b'\n');
            let mut stdout = std::io::stdout().lock();
            match stdout.write_all(&line).and_then(|()| stdout.flush()) {
                Ok(()) => 0,
                Err(_) => 1,
            }
        }
        Ok(None) | Err(_) => 1,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;

    /// A private scratch directory that is deleted when dropped.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static COUNTER: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "flashburn-askpass-test-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::SeqCst)
            ));
            std::fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).ok();
        }
    }

    fn socket_of(server: &AskpassServer) -> PathBuf {
        server.dir.join("socket")
    }

    /// Wait for the next request, as the user interface would on its ticks.
    fn next_request(server: &AskpassServer) -> AskpassRequest {
        for _ in 0..400 {
            if let Some(request) = server.try_request() {
                return request;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("no askpass request arrived");
    }

    #[test]
    fn password_is_redacted_and_wiped() {
        let mut password = Password::from("hunter2");
        assert_eq!(format!("{password:?}"), "Password(<redacted>)");
        assert_eq!(
            format!("{:?}", AskpassReply::Password(Password::from("hunter2"))),
            "Password(Password(<redacted>))"
        );
        assert_eq!(password.char_count(), 7);

        password.pop();
        assert_eq!(password, Password::from("hunter"));
        password.push('ø');
        assert_eq!(password.char_count(), 7);

        // The buffer never moves, so wiping it leaves no copy behind.
        let before = password.0.as_ptr();
        for _ in 0..(2 * MAX_PASSWORD) {
            password.push('x');
        }
        assert_eq!(password.0.as_ptr(), before);
        assert!(password.0.len() <= MAX_PASSWORD);

        password.clear();
        assert!(password.is_empty());
        // SAFETY: the allocation is still owned by `password`; only its
        // length was reset.
        let bytes = unsafe { std::slice::from_raw_parts(before, MAX_PASSWORD) };
        assert!(bytes.iter().all(|b| *b == 0), "the old contents are wiped");
    }

    #[test]
    fn server_files_are_private_and_removed_afterwards() {
        let parent = TempDir::new();
        let server = AskpassServer::start(&parent.0, Path::new("/opt/flash burn/bin")).unwrap();
        let dir = server.dir.clone();

        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&socket_of(&server)), 0o600);
        assert_eq!(mode(server.helper_path()), 0o700);
        assert!(dir.file_name().unwrap().len() > "askpass-".len() + 8);

        // The wrapper is a single executable that passes the socket along,
        // with awkward paths quoted.
        let script = std::fs::read_to_string(server.helper_path()).unwrap();
        assert!(script.starts_with("#!/bin/sh\nexec '/opt/flash burn/bin' _askpass --socket "));
        assert!(script.trim_end().ends_with("-- \"$@\""), "{script}");
        assert!(script.contains(&socket_of(&server).to_string_lossy().into_owned()));

        drop(server);
        assert!(!dir.exists(), "socket and wrapper are removed");

        // Two servers never share a directory.
        let a = AskpassServer::start(&parent.0, Path::new("/x")).unwrap();
        let b = AskpassServer::start(&parent.0, Path::new("/x")).unwrap();
        assert_ne!(a.dir, b.dir);
    }

    #[test]
    fn prompt_goes_one_way_and_the_password_the_other() {
        let parent = TempDir::new();
        let server = AskpassServer::start(&parent.0, Path::new("/x")).unwrap();
        let socket = socket_of(&server);

        let helper =
            std::thread::spawn(move || request_password(&socket, "[sudo] password for me: "));
        let request = next_request(&server);
        assert_eq!(request.prompt, "[sudo] password for me:");
        request.answer(AskpassReply::Password(Password::from("pässword 123")));

        let received = helper.join().unwrap().unwrap().expect("a password");
        assert_eq!(&received[..], "pässword 123".as_bytes());
    }

    #[test]
    fn cancel_and_unanswered_requests_give_no_password() {
        let parent = TempDir::new();
        let server = AskpassServer::start(&parent.0, Path::new("/x")).unwrap();

        let socket = socket_of(&server);
        let helper = std::thread::spawn(move || request_password(&socket, "prompt"));
        next_request(&server).answer(AskpassReply::Cancel);
        assert_eq!(helper.join().unwrap().unwrap(), None);

        // A request that is dropped without an answer counts as a cancel.
        let socket = socket_of(&server);
        let helper = std::thread::spawn(move || request_password(&socket, "prompt"));
        drop(next_request(&server));
        assert_eq!(helper.join().unwrap().unwrap(), None);

        // Each attempt is a new connection, as with sudo's retries.
        let socket = socket_of(&server);
        let helper = std::thread::spawn(move || request_password(&socket, "again"));
        let request = next_request(&server);
        assert_eq!(request.prompt, "again");
        request.answer(AskpassReply::Password(Password::from("x")));
        assert!(helper.join().unwrap().unwrap().is_some());
    }

    #[test]
    fn stopping_the_server_releases_a_waiting_helper() {
        let parent = TempDir::new();
        let server = AskpassServer::start(&parent.0, Path::new("/x")).unwrap();
        let socket = socket_of(&server);
        let helper = std::thread::spawn(move || request_password(&socket, "prompt"));
        let request = next_request(&server);

        // The user interface goes away while the question is open.
        drop(server);
        assert_eq!(helper.join().unwrap().unwrap(), None);
        // Answering afterwards is harmless.
        request.answer(AskpassReply::Password(Password::from("late")));

        // With the socket gone, a helper fails instead of hanging.
        assert_eq!(helper_main(&parent.0.join("nowhere"), "prompt"), 1);
    }

    #[test]
    fn overlong_prompts_are_cut_not_trusted() {
        let parent = TempDir::new();
        let server = AskpassServer::start(&parent.0, Path::new("/x")).unwrap();
        let socket = socket_of(&server);
        let long = "p".repeat(3 * MAX_MESSAGE);
        let helper = std::thread::spawn(move || request_password(&socket, &long));
        let request = next_request(&server);
        assert_eq!(request.prompt.len(), MAX_MESSAGE);
        request.answer(AskpassReply::Cancel);
        assert_eq!(helper.join().unwrap().unwrap(), None);
    }

    #[test]
    fn peer_uid_is_read_from_the_socket_and_only_our_own_is_trusted() {
        let (a, b) = UnixStream::pair().unwrap();
        // SAFETY: `geteuid` has no preconditions and cannot fail.
        let own = unsafe { libc::geteuid() };
        assert_eq!(peer_uid(&a).unwrap(), own);
        assert_eq!(peer_uid(&b).unwrap(), own);

        assert!(peer_is_trusted(own, own));
        assert!(!peer_is_trusted(own.wrapping_add(1), own));
        // Not even root is given the password of another user's session.
        if own != 0 {
            assert!(!peer_is_trusted(0, own));
        }
    }
}
