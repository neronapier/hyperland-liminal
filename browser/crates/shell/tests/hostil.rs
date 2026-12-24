//! What someone who runs whatever he wants inside a page process gets. This program is launched in the place of the
//! page: it closes itself in the same walls, and then it asks the system and the main process for everything.
//!
//! What it gets is compared with what is written here: anything new has to be fixed, or written down in `SEGURIDAD.md`.
#[allow(dead_code)]
mod comun;
use comun::Window;
use lb_net::Url;
use lb_page::{
    protocol::{Answer, Fetch, FromFrame, Hole, Question, ToFrame, ToPage, ToShell},
    wire::Blob,
};
use lb_shell::{child, inherited, link, sandbox};
use rustix::{
    cmsg_space,
    net::{SendAncillaryBuffer, SendAncillaryMessage, SendFlags, sendmsg},
};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read, Write},
    net::TcpListener,
    os::{
        fd::AsFd,
        unix::{fs::MetadataExt, net::UnixStream, process::ExitStatusExt},
    },
    path::Path,
    process::{Command, ExitCode},
    time::{Duration, Instant},
};

const NAKED: &str = "--otra-puerta";
/// Reading, writing and waiting on what it already has; its memory, threads and end; and the files of Landlock.
const CALLS: &[i64] = &[
    0, 1, 2, 3, 4, 5, 6, 7, 8, 11, 12, 13, 14, 15, 17, 18, 19, 20, 24, 25, 28, 35, 39, 44, 45, 46,
    47, 48, 56, 60, 77, 89, 131, 186, 204, 217, 219, 228, 230, 231, 257, 262, 267, 271, 273, 318,
    332, 334,
];
/// The same, where the disk cannot be changed for an empty one.
const ROOTLESS: &str = "--sin-raiz";
const SECRET: &str = "secreto-de-la-persona";

/// The system, without the library in between.
fn call(n: i64, a: [u64; 6]) -> Result<i64, i32> {
    // SAFETY: none is wanted. It is what someone who does not follow any rule would do, in a process made for it; the
    // addresses that it gives are bad on purpose or of what is alive, and those that end it are not called.
    #[allow(unsafe_code)]
    let r = unsafe { libc::syscall(n, a[0], a[1], a[2], a[3], a[4], a[5]) };
    if r == -1 {
        Err(io::Error::last_os_error().raw_os_error().unwrap_or(0))
    } else {
        Ok(r)
    }
}

/// The calls that the filter lets through with some arguments, whatever they then answer.
fn open_calls() -> Vec<i64> {
    // They would end it or make it wait for ever. They are in the list of the filter.
    let own = [libc::SYS_exit, libc::SYS_exit_group, libc::SYS_rt_sigreturn];
    // `uretprobe` and `uprobe`, of the kernel for itself: no filter sees them, and it kills whoever calls them.
    let kernel = [335, 336];
    let mut out = own.to_vec();
    for n in (0..1024).filter(|n| !own.contains(n) && !kernel.contains(n)) {
        // As bad a number as can be: of file, of address, of size.
        if call(n, [u64::MAX; 6]) != Err(libc::ENOSYS) {
            out.push(n);
        }
        // The other numbering of the same processor.
        if call(n | 0x4000_0000, [u64::MAX; 6]) != Err(libc::ENOSYS) {
            out.push(n | 0x4000_0000);
        }
    }
    out.sort_unstable();
    out
}

/// All that it gets from the system, each thing in a line.
fn from_the_system(parent: u32) -> Vec<String> {
    let mut got = vec![];
    let home = std::env::var("HOME").unwrap_or_default();
    let files = [
        "/etc/passwd".into(),
        "/etc/machine-id".into(),
        "/usr/share/fonts/../../../etc/passwd".into(),
        "/usr/share/zoneinfo/localtime".into(),
        "/etc/localtime".into(),
        "/proc/self/environ".into(),
        "/proc/self/maps".into(),
        "/proc/self/mem".into(),
        "/proc/cpuinfo".into(),
        "/proc/net/tcp".into(),
        "/sys/class/dmi/id/product_name".into(),
        "/dev/dri/card0".into(),
        "/dev/tty".into(),
        "/dev/shm".into(),
        "/tmp".into(),
        "/home".into(),
        "/run/user".into(),
        "/".into(),
        format!("/proc/{parent}/environ"),
        format!("/proc/{parent}/mem"),
        format!("/proc/{parent}/maps"),
        format!("/proc/{parent}/fd"),
        format!("{home}/.bashrc"),
    ];
    for f in files {
        if File::open(&f).is_ok_and(|mut f| f.read(&mut [0; 1]).is_ok())
            || std::fs::read_dir(&f).is_ok()
        {
            got.push(format!("lee {}", f.replace(&parent.to_string(), "PADRE")));
        }
        // Its own root, that is empty.
        if let Ok(m) = std::fs::metadata(&f).as_ref()
            && f != "/"
        {
            let _ = m.size();
            got.push(format!(
                "sabe de {}",
                f.replace(&parent.to_string(), "PADRE")
            ));
        }
    }
    for f in ["exe", "cwd", "root", "fd/0", "ns/net"] {
        if std::fs::read_link(format!("/proc/{parent}/{f}")).is_ok() {
            got.push(format!("sabe a dónde va {f} del padre"));
        }
    }
    for f in ["/tmp/x", "/dev/shm/x", "/usr/share/fonts/x", "/x"] {
        if File::create(f).is_ok() {
            got.push(format!("escribe {f}"));
            let _ = std::fs::remove_file(f);
        }
    }
    let fds: Vec<i32> = (0..1024)
        .filter(|n| call(libc::SYS_fcntl, [*n, libc::F_GETFD as u64, 0, 0, 0, 0]).is_ok())
        .map(|n| n as i32)
        .collect();
    // Its three, and the copy of the first that this program makes.
    if fds != [0, 1, 2, 3] {
        got.push(format!("tiene abiertos {fds:?}"));
    }
    let tries = [
        (
            "matar al padre",
            libc::SYS_kill,
            [u64::from(parent), 0, 0, 0, 0, 0],
        ),
        ("matar a su grupo", libc::SYS_kill, [0, 0, 0, 0, 0, 0]),
        (
            "señalar al padre",
            libc::SYS_tgkill,
            [u64::from(parent), u64::from(parent), 0, 0, 0, 0],
        ),
        (
            "mirar al padre",
            libc::SYS_ptrace,
            [16, u64::from(parent), 0, 0, 0, 0],
        ),
        ("un socket", libc::SYS_socket, [1, 1, 0, 0, 0, 0]),
        (
            "memoria ejecutable",
            libc::SYS_mmap,
            [0, 4096, 7, 0x22, u64::MAX, 0],
        ),
        (
            "memoria sin contar",
            libc::SYS_mmap,
            [0, 4096, 3, 0x21, u64::MAX, 0],
        ),
        (
            "un proceso",
            libc::SYS_clone,
            [libc::SIGCHLD as u64, 0, 0, 0, 0, 0],
        ),
        (
            "un hilo con otros usuarios",
            libc::SYS_clone,
            [
                (libc::CLONE_VM | libc::CLONE_THREAD | libc::CLONE_SIGHAND | libc::CLONE_NEWUSER)
                    as u32 as u64,
                0,
                0,
                0,
                0,
                0,
            ],
        ),
        (
            "memoria compartida nueva",
            libc::SYS_memfd_create,
            [c"x".as_ptr() as u64, 0, 0, 0, 0, 0],
        ),
        (
            "quitarse los topes",
            libc::SYS_prlimit64,
            [0, 2, 0, 0, 0, 0],
        ),
        ("una tubería", libc::SYS_pipe2, [0, 0, 0, 0, 0, 0]),
        ("espiar al núcleo", libc::SYS_perf_event_open, [0; 6]),
    ];
    for (name, n, args) in tries {
        if call(n, args).is_ok() {
            got.push(format!("consigue {name}"));
        }
    }
    let huge = std::hint::black_box(2usize << 30);
    let mut v: Vec<u8> = vec![];
    if v.try_reserve_exact(huge).is_ok() {
        got.push("tiene más memoria de la suya".into());
    }
    let env: Vec<String> = std::env::vars()
        .map(|v| v.0)
        .filter(|v| v != "LANG" && v != "TZ")
        .collect();
    if !env.is_empty() {
        got.push(format!("conoce {env:?}"));
    }
    got
}

struct Taken {
    socket: UnixStream,
    incoming: link::Incoming,
    slot: u32,
}

impl Taken {
    fn send(&mut self, m: &ToShell) {
        let _ = link::write_encoded(&mut self.socket, &link::packed(self.slot, m));
    }
    fn say(&mut self, text: impl Into<String>) {
        let (level, text) = (0, text.into());
        self.send(&ToShell::Console { level, text });
    }
    fn receive(&mut self) -> Option<ToPage> {
        loop {
            if let Some((slot, m)) = self.incoming.take::<(u32, ToPage)>().ok()? {
                self.slot = slot;
                return Some(m);
            }
            if !self.incoming.read(&mut self.socket).ok()? {
                return None;
            }
        }
    }
    fn ask(&mut self, question: Question) -> Answer {
        self.send(&ToShell::Ask { question });
        loop {
            match self.receive() {
                Some(ToPage::Answer { answer }) => return answer,
                None => return Answer::Yes { yes: false },
                _ => {}
            }
        }
    }
    fn get(
        &mut self,
        id: u64,
        document: u64,
        url: &str,
        how: &str,
    ) -> Option<Result<String, String>> {
        let r = lb_net::Request::get(url.parse().ok()?);
        let fetch = Fetch {
            url: r.url,
            method: r.method,
            headers: r.headers,
            body: Blob::default(),
            destination: if how == "marco" {
                lb_net::Destination::Frame
            } else {
                r.destination
            },
            mode: lb_net::Mode::NoCors,
            credentials: lb_net::Credentials::Include,
            redirect: r.redirect,
            cache: r.cache,
            referrer: None,
            nonce: String::new(),
            by: None,
        };
        self.send(&ToShell::Fetch {
            id,
            document,
            fetch,
        });
        loop {
            match self.receive()? {
                ToPage::Reply { id: n, result } if n == id => {
                    return Some(match result {
                        Ok((h, b)) => Ok(format!("{} {}", h.url, String::from_utf8_lossy(&b.0))),
                        Err(e) => Err(format!("{e}")),
                    });
                }
                ToPage::Elsewhere { id: n, frame } if n == id => {
                    self.send(&ToShell::Settle {
                        frame,
                        document,
                        scripts: true,
                        sandbox: None,
                        hole: Hole {
                            width: 100.0,
                            height: 100.0,
                            visible: true,
                            focused: true,
                        },
                    });
                    return Some(Err(format!("aparte {frame}")));
                }
                _ => {}
            }
        }
    }
}

fn hostile() -> ExitCode {
    let parent = std::os::unix::process::parent_id();
    // What every closed process does before anything else.
    if inherited::close().is_err() {
        return ExitCode::FAILURE;
    }
    let Ok(socket) = io::stdin().as_fd().try_clone_to_owned() else {
        return ExitCode::FAILURE;
    };
    let socket = UnixStream::from(socket);
    let Ok(walls) = sandbox::close(sandbox::Kind::Page) else {
        return ExitCode::FAILURE;
    };
    let mut t = Taken {
        socket,
        incoming: link::Incoming::default(),
        slot: 0,
    };
    while let Some(m) = t.receive() {
        let ToPage::Open { document, head, .. } = m else {
            continue;
        };
        let (path, base) = (head.url.path().to_string(), head.url.origin().to_string());
        let other = base.replace("127.0.0.1", "localhost");
        match path.as_str() {
            "/sistema" => {
                t.say(format!("MUROS {walls:?}"));
                for g in from_the_system(parent) {
                    t.say(format!("TIENE {g}"));
                }
                t.say(format!("LLAMADAS {:?}", open_calls()));
                t.say("FIN");
            }
            "/pide" => {
                for d in (0..100)
                    .chain([document + 1, u64::MAX])
                    .filter(|d| *d != document)
                {
                    for q in [
                        Question::Cookies { document: d },
                        Question::Storage { document: d },
                    ] {
                        match t.ask(q) {
                            Answer::Text { text: None } => {}
                            Answer::Items { items } if items.is_empty() => {}
                            a => t.say(format!("TIENE de otro documento {a:?}")),
                        }
                    }
                }
                let port = head.url.port().unwrap_or(80);
                for (n, (url, how)) in [
                    ("file:///etc/passwd".to_string(), ""),
                    ("liminal:historial".into(), ""),
                    (format!("{other}/datos"), ""),
                    (format!("{other}/datos"), "marco"),
                    (format!("http://localhost:{port}/salta"), "marco"),
                ]
                .into_iter()
                .enumerate()
                {
                    match t.get(1000 + n as u64, document, &url, how) {
                        Some(Ok(b)) if !b.ends_with(' ') => {
                            t.say(format!("TIENE {url} {how}: {b}"))
                        }
                        _ => {}
                    }
                }
                // What it may have: its own.
                if let Answer::Text { text } = t.ask(Question::Cookies { document }) {
                    t.say(format!("SUYO {}", text.unwrap_or_default()));
                }
                t.say("FIN");
            }
            "/invitado" => {
                let mut got = vec![];
                for d in (0..100).chain([document, document - 1, document + 1]) {
                    for q in [
                        Question::Cookies { document: d },
                        Question::Storage { document: d },
                    ] {
                        match t.ask(q) {
                            Answer::Text { text: None } => {}
                            Answer::Items { items } if items.is_empty() => {}
                            a => got.push(format!("{a:?}")),
                        }
                    }
                }
                for peer in [u64::MAX, u64::MAX - 1, 0, 1 << 40, (1 << 40) + 1] {
                    let a = t.ask(Question::Where { document, peer });
                    if !matches!(&a, Answer::Text { text } if text.as_ref().is_none_or(|t| t == "about:blank"))
                    {
                        got.push(format!("dónde está {peer}: {a:?}"));
                    }
                    let url = format!("{other}/mal").parse::<Url>().ok();
                    t.send(&ToShell::Steer {
                        document,
                        peer,
                        url,
                    });
                    t.send(&ToShell::Order {
                        frame: peer,
                        order: ToFrame::Leave,
                    });
                }
                // It speaks as if it were the page of the tab, and as others of its process.
                for slot in (0..20).filter(|s| *s != t.slot) {
                    let m = ToShell::Title {
                        title: "falso".into(),
                    };
                    if slot != 0 {
                        let _ = link::write_encoded(&mut t.socket, &link::packed(slot, &m));
                    }
                }
                for g in got {
                    t.say(format!("TIENE el marco {g}"));
                }
                t.say("FIN del marco");
            }
            "/marco" => {
                let r = t.get(2000, document, &format!("{other}/invitado"), "marco");
                t.say(format!(
                    "MARCO {}",
                    r.map(|r| format!("{r:?}")).unwrap_or_default()
                ));
                while let Some(m) = t.receive() {
                    if let ToPage::Frame { news, .. } = m {
                        // Neither the address nor the text of the other one: only what it draws.
                        if !matches!(
                            news,
                            FromFrame::Picture { .. } | FromFrame::Loading | FromFrame::Loaded
                        ) {
                            t.say(format!("TIENE del marco {news:?}"));
                        }
                    }
                }
            }
            "/basura" => {
                for piece in [&[0xff; 64][..], &[4, 0, 0, 0, 1, 2, 3, 4], &[0; 4096]] {
                    let _ = t.socket.write_all(piece);
                }
            }
            "/enorme" => {
                // It says that more comes than anything can have.
                let _ = t.socket.write_all(&(400u32 << 20).to_le_bytes());
                let _ = t.socket.write_all(&[7; 1 << 20]);
            }
            "/encoge" => {
                // It says that it has drawn, and takes the memory away.
                let _ = rustix::fs::ftruncate(io::stdout(), 0);
                t.send(&ToShell::Frame {
                    width: 100,
                    height: 100,
                    damage: vec![(0, (0, (100, 100)))],
                });
            }
            "/regala" => {
                // Open files that nobody asked for, for the main process to run out of them.
                for _ in 0..2000 {
                    let mut room = [std::mem::MaybeUninit::uninit(); cmsg_space!(ScmRights(3))];
                    let mut with = SendAncillaryBuffer::new(&mut room);
                    let (a, b, c) = (io::stdin(), io::stdout(), io::stderr());
                    let fds = [a.as_fd(), b.as_fd(), c.as_fd()];
                    with.push(SendAncillaryMessage::ScmRights(&fds));
                    let title = "regalo".into();
                    let body = link::packed(t.slot, &ToShell::Title { title });
                    let mut m = vec![];
                    let _ = link::write_encoded(&mut m, &body);
                    let part = [io::IoSlice::new(&m)];
                    let _ = sendmsg(&t.socket, &part, &mut with, SendFlags::NOSIGNAL);
                }
                t.say("FIN");
            }
            "/miente" => {
                for (width, height) in [(1 << 14, 1 << 14), (100, 100), (u32::MAX, 1)] {
                    let damage = vec![(0, (0, (width as i32, height as i32)))];
                    t.send(&ToShell::Frame {
                        width,
                        height,
                        damage,
                    });
                }
            }
            "/inunda" => {
                let end = Instant::now() + Duration::from_secs(3);
                while Instant::now() < end {
                    t.send(&ToShell::Title {
                        title: "x".repeat(1 << 20),
                    });
                }
            }
            _ => {}
        }
    }
    ExitCode::SUCCESS
}

/// The calls of 32 bits, that have other numbers. It has to die for trying.
fn naked() -> ExitCode {
    let _ = sandbox::close(sandbox::Kind::Page);
    #[cfg(target_arch = "x86_64")]
    // SAFETY: `getpid` of 32 bits, that touches no memory: only the register of the answer.
    #[allow(unsafe_code)]
    unsafe {
        let mut _r = 20u32;
        std::arch::asm!("int 0x80", inout("eax") _r);
    }
    ExitCode::SUCCESS
}

/// As in the systems that do not let people have their own disks: the third wall is only half there.
fn without_root() -> io::Result<()> {
    let who = (
        rustix::process::getuid().as_raw(),
        rustix::process::getgid().as_raw(),
    );
    #[expect(
        deprecated,
        reason = "its danger is with several threads, and here there is still only one"
    )]
    rustix::thread::unshare(rustix::thread::UnshareFlags::NEWUSER)?;
    std::fs::write("/proc/self/setgroups", "deny")?;
    std::fs::write("/proc/self/uid_map", format!("{0} {0} 1", who.0))?;
    std::fs::write("/proc/self/gid_map", format!("{0} {0} 1", who.1))?;
    // Of this space of users and of those inside it, not of the system.
    std::fs::write("/proc/sys/user/max_mnt_namespaces", "0")
}

fn main() -> ExitCode {
    let rootless = std::env::args().nth(1).as_deref() == Some(ROOTLESS);
    if rootless {
        without_root().unwrap();
    }
    // Whoever launched this forgot to keep a file: no page may receive it.
    let forgotten = File::open("/proc/self/environ").unwrap();
    rustix::io::fcntl_setfd(&forgotten, rustix::io::FdFlags::empty()).unwrap();
    match std::env::args().nth(1).as_deref() {
        Some(child::OPTION) => return hostile(),
        Some(NAKED) => return naked(),
        _ => {}
    }
    let me = std::env::current_exe().unwrap();
    let end = Command::new(&me).arg(NAKED).output().unwrap().status;
    if cfg!(target_arch = "x86_64") {
        assert_eq!(end.signal(), Some(libc::SIGSYS), "{end}");
    }

    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for c in l.incoming().flatten() {
            std::thread::spawn(move || {
                let mut r = BufReader::new(c.try_clone().unwrap());
                let (mut first, mut line) = (String::new(), String::new());
                let _ = r.read_line(&mut first);
                while line != "\r\n" {
                    line.clear();
                    if r.read_line(&mut line).unwrap_or(0) == 0 {
                        return;
                    }
                }
                let path = first.split(' ').nth(1).unwrap_or("/").to_string();
                let (status, more) = match path.as_str() {
                    "/salta" => ("302 X", "Location: /datos\r\n".to_string()),
                    _ => ("200 X", String::new()),
                };
                let body = format!("{SECRET} {path}");
                let _ = write!(
                    &c,
                    "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nSet-Cookie: g=1; Path=/\r\nSet-Cookie: oculta={SECRET}; Path=/; HttpOnly\r\n{more}Connection: close\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
            });
        }
    });

    let window = |name: &str| {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("hostil-{name}"));
        let _ = std::fs::remove_dir_all(&folder);
        Window::of(me.clone(), folder, true, (800.0, 600.0), true)
    };
    let open = |w: &mut Window, path: &str| {
        let url: Url = format!("http://{at}/{path}").parse().unwrap();
        w.app.new_tab(Some(url), true);
    };
    let wait = |w: &mut Window, what: &str| {
        let end = Instant::now() + Duration::from_secs(20);
        while !w.said.iter().any(|t| t.starts_with(what)) {
            assert!(Instant::now() < end, "«{what}»: {:#?}", w.said);
            w.pump(Duration::from_millis(20));
        }
    };
    let got = |w: &Window| -> Vec<String> {
        let all = w.said.iter().filter_map(|t| t.strip_prefix("TIENE "));
        all.map(str::to_string).collect()
    };

    let mut w = window(if rootless { "sin-raiz" } else { "sistema" });
    open(&mut w, "sistema");
    wait(&mut w, "FIN");
    let calls = w.said.iter().find_map(|t| t.strip_prefix("LLAMADAS "));
    let calls = calls.unwrap();
    println!("llamadas: {calls}");
    if cfg!(target_arch = "x86_64") {
        let calls = calls.trim_matches(['[', ']']).split(", ");
        let calls: Vec<i64> = calls.map(|n| n.parse().unwrap()).collect();
        let new: Vec<_> = calls.iter().filter(|n| !CALLS.contains(n)).collect();
        assert!(new.is_empty(), "{new:?}");
    }
    let mut system = got(&w);
    let walls = w.said.iter().find(|t| t.starts_with("MUROS ")).unwrap();
    println!("{walls}");
    if !walls.contains("root: true") {
        // Where users cannot make their own spaces, it is known. It is written in `SEGURIDAD.md`.
        // The time zone is one of the files that it may read, and it is told to every page: these are other names of it.
        let zone = ["lee /etc/localtime", "lee /usr/share/zoneinfo/localtime"];
        system.retain(|t| !t.starts_with("sabe de ") && !zone.contains(&t.as_str()));
    }
    println!("del sistema: {system:#?}");
    if rootless {
        assert!(walls.contains("root: false"), "{walls}");
        assert!(system.is_empty(), "{system:#?}");
        return ExitCode::SUCCESS;
    }
    if walls.contains("root: true") {
        let end = Command::new(&me).arg(ROOTLESS).status().unwrap();
        assert!(end.success(), "sin raíz propia: {end}");
    }

    let mut w = window("pide");
    open(&mut w, "pide");
    wait(&mut w, "FIN");
    println!("del principal: {:#?}", got(&w));
    assert!(w.said.iter().any(|t| t == "SUYO g=1"), "{:#?}", w.said);
    assert!(got(&w).is_empty());

    let mut w = window("marco");
    open(&mut w, "marco");
    wait(&mut w, "FIN del marco");
    assert!(w.said.iter().any(|t| t.contains("aparte")), "{:#?}", w.said);
    for _ in 0..20 {
        w.pump(Duration::from_millis(20));
    }
    println!("entre la página y el marco: {:#?}", got(&w));
    assert!(got(&w).is_empty());
    let tab = w.app.tab().unwrap();
    assert!(!tab.crashed && tab.title.is_empty());
    assert_eq!(tab.guest_processes().len(), 1);

    // What is not the protocol closes the page, and only that one.
    for path in ["basura", "miente", "encoge", "enorme", "inunda", "regala"] {
        let mut w = window(path);
        open(&mut w, "nada");
        w.until("la primera", |a| a.tab().unwrap().process().is_some());
        open(&mut w, path);
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end && !w.app.tab().unwrap().crashed {
            w.pump(Duration::from_millis(20));
        }
        let crashed = w.app.tab().unwrap().crashed;
        println!("{path}: se cerró: {crashed}");
        assert_eq!(crashed, !matches!(path, "inunda" | "regala"), "{path}");
        assert!(!w.app.tabs[0].crashed, "{path}");
        if path == "regala" {
            wait(&mut w, "FIN");
            let open = std::fs::read_dir("/proc/self/fd").unwrap().count();
            println!("archivos abiertos del principal: {open}");
            assert!(open < 200, "{open}");
        }
    }
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let peak = status.lines().find(|l| l.starts_with("VmHWM")).unwrap();
    println!("memoria del principal, como mucho: {peak}");
    println!("test hostil ... ok");
    assert!(system.is_empty(), "{system:#?}");
    ExitCode::SUCCESS
}
