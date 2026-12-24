//! Opens the packed bodies out of the main process, that has the cookies and the network. There is a process for each
//! site that answers, closed like that of a page and with even less: it cannot read a single file.
use crate::{sandbox, service::lock};
use lb_net::decode::{self, Unpack};
use rustix::{
    cmsg_space,
    net::{
        RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer,
        SendAncillaryMessage, SendFlags, recvmsg, sendmsg,
    },
};
use std::{
    any::Any,
    collections::HashMap,
    io::{self, IoSlice, IoSliceMut},
    os::{
        fd::{AsFd, OwnedFd},
        unix::net::UnixStream,
    },
    path::PathBuf,
    process::{Child, Command, ExitCode, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

pub const OPTION: &str = "--descomprimir";
/// Bodies at the same time in one process: each one can need several megabytes.
const MAX_BODIES: usize = 32;
/// Processes of one site, and of all.
const MAX_OF_SITE: usize = 8;
const MAX_PROCESSES: usize = 64;
/// Without anything to do, it closes.
const REST: Duration = Duration::from_secs(8);

struct Worker {
    child: Child,
    control: UnixStream,
    /// One more for each body that it is opening.
    busy: Arc<()>,
    since: Instant,
}

impl Worker {
    fn start(program: &PathBuf) -> io::Result<Self> {
        let (control, theirs) = UnixStream::pair()?;
        let child = Command::new(program)
            .arg(OPTION)
            .env_clear()
            .stdin(Stdio::from(OwnedFd::from(theirs)))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(Self {
            child,
            control,
            busy: Arc::new(()),
            since: Instant::now(),
        })
    }

    fn bodies(&self) -> usize {
        Arc::strong_count(&self.busy) - 1
    }

    fn give(&mut self) -> io::Result<(UnixStream, Arc<()>)> {
        let (ours, theirs) = UnixStream::pair()?;
        let mut room = [std::mem::MaybeUninit::uninit(); cmsg_space!(ScmRights(1))];
        let mut with = SendAncillaryBuffer::new(&mut room);
        let fds = [theirs.as_fd()];
        with.push(SendAncillaryMessage::ScmRights(&fds));
        let flags = SendFlags::NOSIGNAL | SendFlags::DONTWAIT;
        sendmsg(&self.control, &[IoSlice::new(&[0])], &mut with, flags)?;
        self.since = Instant::now();
        Ok((ours, self.busy.clone()))
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

type All = HashMap<String, Vec<Worker>>;

pub struct Unpackers {
    program: PathBuf,
    all: Arc<Mutex<All>>,
}

impl Unpackers {
    pub fn new(program: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            program,
            all: Arc::default(),
        })
    }

    /// The processes there are now, for the tests and the measures.
    pub fn processes(&self) -> Vec<(String, u32)> {
        let all = lock(&self.all);
        let each = |(s, w): (&String, &Vec<Worker>)| {
            w.iter()
                .map(|w| (s.clone(), w.child.id()))
                .collect::<Vec<_>>()
        };
        all.iter().flat_map(each).collect()
    }
}

/// Those that have ended, by themselves or for having nothing to do.
fn tidy(all: &mut All, rest: Duration) {
    all.retain(|_, w| {
        w.retain_mut(|w| {
            let idle = w.bodies() == 0 && w.since.elapsed() >= rest;
            !idle && matches!(w.child.try_wait(), Ok(None))
        });
        !w.is_empty()
    });
}

/// While there is some, looks from time to time at which ones are left over.
fn watch(all: Arc<Mutex<All>>) -> io::Result<()> {
    let run = move || {
        loop {
            std::thread::sleep(REST / 4);
            let mut all = lock(&all);
            tidy(&mut all, REST);
            if all.is_empty() {
                return;
            }
        }
    };
    std::thread::Builder::new()
        .name("descomprimir".into())
        .stack_size(128 << 10)
        .spawn(run)
        .map(|_| ())
}

impl Unpack for Unpackers {
    fn open(&self, site: &str) -> io::Result<(UnixStream, Box<dyn Any + Send>)> {
        let mut all = lock(&self.all);
        let was_empty = all.is_empty();
        let free = |w: &&mut Worker| w.bodies() < MAX_BODIES;
        if let Some(w) = all.get_mut(site).and_then(|w| w.iter_mut().find(free))
            && let Ok((s, busy)) = w.give()
        {
            return Ok((s, Box::new(busy)));
        }
        tidy(&mut all, REST);
        if all.values().map(Vec::len).sum::<usize>() >= MAX_PROCESSES {
            tidy(&mut all, Duration::ZERO);
        }
        let of_site = all.get(site).map_or(0, Vec::len);
        if of_site >= MAX_OF_SITE || all.values().map(Vec::len).sum::<usize>() >= MAX_PROCESSES {
            return Err(io::ErrorKind::QuotaExceeded.into());
        }
        let mut w = Worker::start(&self.program)?;
        let (s, busy) = w.give()?;
        all.entry(site.into()).or_default().push(w);
        if was_empty {
            watch(self.all.clone())?;
        }
        Ok((s, Box::new(busy)))
    }
}

/// The process itself. Its standard input is where the sockets of the bodies come from.
pub fn run() -> ExitCode {
    let Ok(control) = io::stdin().as_fd().try_clone_to_owned() else {
        return ExitCode::FAILURE;
    };
    match sandbox::close(sandbox::Kind::Unpack) {
        Ok(w) if w.files && w.calls => {}
        _ => return ExitCode::FAILURE,
    }
    while let Some(s) = receive(&control) {
        let serve = move || drop(decode::serve(s));
        if std::thread::Builder::new()
            .stack_size(512 << 10)
            .spawn(serve)
            .is_err()
        {
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

fn receive(control: &OwnedFd) -> Option<UnixStream> {
    loop {
        let mut room = [std::mem::MaybeUninit::uninit(); cmsg_space!(ScmRights(1))];
        let mut with = RecvAncillaryBuffer::new(&mut room);
        let mut byte = [0];
        let got = recvmsg(
            control,
            &mut [IoSliceMut::new(&mut byte)],
            &mut with,
            RecvFlags::CMSG_CLOEXEC,
        );
        match got {
            Err(rustix::io::Errno::INTR) => continue,
            Ok(r) if r.bytes > 0 => {}
            _ => return None,
        }
        for m in with.drain() {
            if let RecvAncillaryMessage::ScmRights(mut fds) = m {
                return fds.next().map(UnixStream::from);
            }
        }
    }
}
