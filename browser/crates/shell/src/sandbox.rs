//! What a page process cannot do. It is closed from inside, before reading the first byte of the page, and cannot be
//! opened again. There are three independent walls, in case one is missing in this kernel:
//!
//! 1. Its own namespaces: without network cards, nor other processes' memory queues, and with a disk where there is
//!    nothing but the fonts and the time zones: not even the names of the rest.
//! 2. Landlock: of the whole disk, only reading the fonts and the time zones of the system.
//! 3. A list of the few system calls it needs. Running programs, opening sockets or looking at other processes are not
//!    in it.
use landlock::{
    ABI, Access, AccessFs, AccessNet, CompatLevel, Compatible, PathBeneath, PathFd, Ruleset,
    RulesetAttr, RulesetCreatedAttr, Scope,
};
use rustix::{
    mount::{MountFlags, MountPropagationFlags, UnmountFlags},
    process::{DumpableBehavior, Resource, Rlimit, setrlimit},
    thread::UnshareFlags,
};
use seccompiler::{
    BpfProgram, SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter,
    SeccompRule,
};
use std::{collections::BTreeMap, error::Error, fs, io};

/// The fonts, and the rules of the time zones that a page can name.
const READABLE: &[&str] = &[
    "/usr/share/fonts",
    "/usr/local/share/fonts",
    "/usr/share/zoneinfo",
];
/// Memory of a page. If it asks for more, that page closes and not the whole system.
const MEMORY: u64 = 1 << 30;
/// The largest picture that is shared with the main process, that `MEMORY` does not count.
pub const FRAME: u64 = 256 << 20;

/// What the process is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Page,
    /// Only opens packed bodies: it has no files, not even fonts.
    Unpack,
}

impl Kind {
    fn memory(self) -> u64 {
        match self {
            Self::Page => MEMORY,
            Self::Unpack => MEMORY / 2,
        }
    }
}

/// Which walls are up. Without the last two nothing is opened.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Walls {
    pub namespaces: bool,
    /// The disk that it sees has only what it needs. Without it, it can know which files there are.
    pub root: bool,
    pub files: bool,
    pub calls: bool,
}

pub fn close(kind: Kind) -> Result<Walls, Box<dyn Error>> {
    let mut w = Walls::default();
    let limit = |r, n| {
        setrlimit(
            r,
            Rlimit {
                current: Some(n),
                maximum: Some(n),
            },
        )
    };
    limit(Resource::Core, 0)?;
    limit(Resource::Data, kind.memory())?;
    limit(Resource::Nofile, if kind == Kind::Page { 64 } else { 128 })?;
    limit(Resource::Fsize, if kind == Kind::Page { FRAME } else { 0 })?;
    rustix::thread::set_no_new_privs(true)?;
    let who = (
        rustix::process::getuid().as_raw(),
        rustix::process::getgid().as_raw(),
    );
    // Some systems do not let users make them: the other two walls are enough for the same.
    #[expect(
        deprecated,
        reason = "its danger is with several threads, and here there is still only one"
    )]
    let own = |more| {
        let flags = UnshareFlags::NEWUSER | UnshareFlags::NEWNET | UnshareFlags::NEWIPC;
        rustix::thread::unshare(flags | UnshareFlags::NEWUTS | more).is_ok()
    };
    if own(UnshareFlags::NEWNS) {
        w.namespaces = true;
        w.root = root(kind, who).is_ok();
    } else {
        w.namespaces = own(UnshareFlags::empty());
    }
    // From here on, nobody of the same user can look inside. Before, it could not have said who it is.
    rustix::process::set_dumpable_behavior(DumpableBehavior::NotDumpable)?;
    if w.namespaces {
        // Without its own users, those of all the programs of the person would count.
        limit(Resource::Nproc, 512)?;
    }
    w.files = files(kind)?;
    let program: BpfProgram = calls(kind)?;
    seccompiler::apply_filter(&program)?;
    w.calls = true;
    Ok(w)
}

/// Changes the disk that this process sees for an empty one. If it is left halfway, Landlock still closes the files.
fn root(kind: Kind, (user, group): (u32, u32)) -> io::Result<()> {
    // It has to be someone in there, to be able to make folders.
    fs::write("/proc/self/setgroups", "deny")?;
    fs::write("/proc/self/uid_map", format!("{user} {user} 1"))?;
    fs::write("/proc/self/gid_map", format!("{group} {group} 1"))?;
    // Nothing of what is done here is seen outside.
    let alone = MountPropagationFlags::REC | MountPropagationFlags::PRIVATE;
    rustix::mount::mount_change("/", alone)?;
    // Any folder that is there for sure and that is not needed any more.
    let new = "/proc";
    let closed = MountFlags::NOSUID | MountFlags::NODEV | MountFlags::NOEXEC;
    rustix::mount::mount("tmpfs", new, "tmpfs", closed, c"size=64k,mode=755")?;
    let seen = if kind == Kind::Page { READABLE } else { &[] };
    for f in seen.iter().filter(|f| fs::exists(f).unwrap_or(false)) {
        let to = format!("{new}{f}");
        fs::create_dir_all(&to)?;
        rustix::mount::mount_bind_recursive(*f, &to)?;
        let only = closed | MountFlags::BIND | MountFlags::RDONLY;
        rustix::mount::mount_remount(&to, only, "")?;
    }
    rustix::mount::mount_remount(new, closed | MountFlags::RDONLY, "")?;
    rustix::process::chdir(new)?;
    rustix::process::pivot_root(".", ".")?;
    // The old one was left on top of the new one.
    rustix::mount::unmount(".", UnmountFlags::DETACH)?;
    rustix::process::chdir("/")?;
    Ok(())
}

fn files(kind: Kind) -> Result<bool, Box<dyn Error>> {
    let abi = ABI::V6;
    let mut rules = Ruleset::default()
        .set_compatibility(CompatLevel::BestEffort)
        .handle_access(AccessFs::from_all(abi))?
        .handle_access(AccessNet::from_all(abi))?
        .scope(Scope::from_all(abi))?
        .create()?;
    let readable = if kind == Kind::Page { READABLE } else { &[] };
    for f in readable {
        if let Ok(fd) = PathFd::new(f) {
            rules = rules.add_rule(PathBeneath::new(fd, AccessFs::from_read(abi)))?;
        }
    }
    Ok(rules.restrict_self()?.ruleset != landlock::RulesetStatus::NotEnforced)
}

fn calls(kind: Kind) -> Result<BpfProgram, Box<dyn Error>> {
    use libc as l;
    let mut free = vec![
        // The socket and the shared memory it already has.
        l::SYS_read,
        l::SYS_write,
        l::SYS_readv,
        l::SYS_writev,
        l::SYS_recvfrom,
        l::SYS_sendto,
        l::SYS_recvmsg,
        l::SYS_sendmsg,
        l::SYS_shutdown,
        l::SYS_ppoll,
        l::SYS_close,
        // Memory, time and its own end.
        l::SYS_munmap,
        l::SYS_mremap,
        l::SYS_madvise,
        l::SYS_brk,
        l::SYS_futex,
        l::SYS_getrandom,
        l::SYS_clock_gettime,
        l::SYS_clock_nanosleep,
        l::SYS_nanosleep,
        l::SYS_sched_yield,
        l::SYS_sched_getaffinity,
        l::SYS_getpid,
        l::SYS_gettid,
        l::SYS_sigaltstack,
        l::SYS_rt_sigaction,
        l::SYS_rt_sigprocmask,
        l::SYS_rt_sigreturn,
        l::SYS_restart_syscall,
        l::SYS_exit,
        l::SYS_exit_group,
        l::SYS_set_robust_list,
        l::SYS_rseq,
    ];
    #[cfg(target_arch = "x86_64")]
    free.push(l::SYS_poll);
    if kind == Kind::Page {
        free.extend([
            // Where it draws.
            l::SYS_pread64,
            l::SYS_pwrite64,
            l::SYS_ftruncate,
            l::SYS_lseek,
            // The fonts. Landlock says which files.
            l::SYS_openat,
            l::SYS_fstat,
            l::SYS_newfstatat,
            l::SYS_statx,
            l::SYS_getdents64,
            l::SYS_readlinkat,
        ]);
        #[cfg(target_arch = "x86_64")]
        free.extend([l::SYS_open, l::SYS_stat, l::SYS_lstat, l::SYS_readlink]);
    }
    let mut rules: BTreeMap<i64, Vec<SeccompRule>> =
        free.into_iter().map(|c| (c, vec![])).collect();
    let word = |arg, op, value: i32| {
        SeccompCondition::new(arg, SeccompCmpArgLen::Dword, op, value as u32 as u64)
    };
    let without = |arg, bits: i32| word(arg, SeccompCmpOp::MaskedEq(bits as u32 as u64), 0);
    // Memory yes, but never memory that can be executed, nor of the kinds that `MEMORY` does not count.
    let uncounted = l::MAP_SHARED | l::MAP_GROWSDOWN | l::MAP_HUGETLB;
    rules.insert(
        l::SYS_mprotect,
        vec![SeccompRule::new(vec![without(2, l::PROT_EXEC)?])?],
    );
    rules.insert(
        l::SYS_mmap,
        vec![SeccompRule::new(vec![
            without(2, l::PROT_EXEC)?,
            without(3, uncounted)?,
        ])?],
    );
    // To end itself; the other programs of the person have the same user.
    let own = std::process::id() as i32;
    rules.insert(
        l::SYS_tgkill,
        vec![SeccompRule::new(vec![word(0, SeccompCmpOp::Eq, own)?])?],
    );
    // Others would let it choose who receives a signal.
    let descriptors = [l::F_GETFD, l::F_SETFD, l::F_GETFL, l::F_DUPFD_CLOEXEC];
    rules.insert(
        l::SYS_fcntl,
        descriptors
            .iter()
            .map(|c| SeccompRule::new(vec![word(1, SeccompCmpOp::Eq, *c)?]))
            .collect::<Result<_, _>>()?,
    );
    // Threads yes, to draw with several; processes no.
    let threads = (l::CLONE_VM | l::CLONE_THREAD | l::CLONE_SIGHAND) as u64;
    let c = SeccompCondition::new(
        0,
        SeccompCmpArgLen::Qword,
        SeccompCmpOp::MaskedEq(threads),
        threads,
    )?;
    rules.insert(l::SYS_clone, vec![SeccompRule::new(vec![c])?]);
    let filter = SeccompFilter::new(
        rules,
        // As in a kernel without that call. For `clone3`, whose flags cannot be read from here, the C library then
        // uses `clone`.
        SeccompAction::Errno(l::ENOSYS as u32),
        SeccompAction::Allow,
        std::env::consts::ARCH.try_into()?,
    )?;
    Ok(filter.try_into()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the kernel would do with the program: only what `seccompiler` writes.
    fn allows(p: &BpfProgram, call: i64, args: [u64; 6]) -> bool {
        let mut data = vec![];
        data.extend((call as u32).to_le_bytes());
        let arch: u32 = if cfg!(target_arch = "x86_64") {
            0xc000_003e
        } else {
            0xc000_00b7
        };
        data.extend(arch.to_le_bytes());
        data.extend(0u64.to_le_bytes());
        args.iter().for_each(|a| data.extend(a.to_le_bytes()));
        let (mut at, mut a) = (0, 0u32);
        loop {
            let i = &p[at];
            at += 1;
            let jump = |yes: bool| usize::from(if yes { i.jt } else { i.jf });
            match i.code {
                0x20 => {
                    let k = i.k as usize;
                    a = u32::from_le_bytes(data[k..k + 4].try_into().unwrap());
                }
                0x54 => a &= i.k,
                0x05 => at += i.k as usize,
                0x15 => at += jump(a == i.k),
                0x25 => at += jump(a > i.k),
                0x35 => at += jump(a >= i.k),
                0x06 => return i.k == 0x7fff_0000,
                c => panic!("instrucción {c:#x}"),
            }
        }
    }

    #[test]
    fn only_the_calls_and_arguments_it_needs() {
        use libc as l;
        let p = calls(Kind::Page).unwrap();
        let own = u64::from(std::process::id());
        let (rw, private) = (
            (l::PROT_READ | l::PROT_WRITE) as u64,
            (l::MAP_PRIVATE | l::MAP_ANONYMOUS) as u64,
        );
        let mmap = |prot, flags| allows(&p, l::SYS_mmap, [0, 4096, prot, flags, u64::MAX, 0]);
        assert!(mmap(rw, private) && mmap(rw, private | l::MAP_STACK as u64));
        assert!(!mmap(rw | l::PROT_EXEC as u64, private));
        // These are not counted in the memory of the page.
        for f in [
            l::MAP_SHARED | l::MAP_ANONYMOUS,
            l::MAP_SHARED_VALIDATE,
            l::MAP_PRIVATE | l::MAP_ANONYMOUS | l::MAP_GROWSDOWN,
            l::MAP_PRIVATE | l::MAP_ANONYMOUS | l::MAP_HUGETLB,
        ] {
            assert!(!mmap(rw, f as u64), "{f:#x}");
        }
        assert!(allows(&p, l::SYS_tgkill, [own, own, 6, 0, 0, 0]));
        assert!(!allows(&p, l::SYS_tgkill, [own + 1, own + 1, 9, 0, 0, 0]));
        for (c, ok) in [
            (l::F_DUPFD_CLOEXEC, true),
            (l::F_GETFD, true),
            (l::F_SETOWN, false),
            (l::F_SETFL, false),
            (l::F_NOTIFY, false),
            (l::F_SETLEASE, false),
        ] {
            assert_eq!(
                allows(&p, l::SYS_fcntl, [3, c as u64, 0, 0, 0, 0]),
                ok,
                "{c}"
            );
        }
        let threads = (l::CLONE_VM | l::CLONE_THREAD | l::CLONE_SIGHAND) as u64;
        assert!(allows(&p, l::SYS_clone, [threads, 0, 0, 0, 0, 0]));
        assert!(!allows(
            &p,
            l::SYS_clone,
            [l::SIGCHLD as u64, 0, 0, 0, 0, 0]
        ));
        for c in [
            l::SYS_socket,
            l::SYS_socketpair,
            l::SYS_connect,
            l::SYS_execve,
            l::SYS_execveat,
            l::SYS_ptrace,
            l::SYS_process_vm_readv,
            l::SYS_pidfd_open,
            l::SYS_kill,
            l::SYS_tkill,
            l::SYS_ioctl,
            l::SYS_prctl,
            l::SYS_prlimit64,
            l::SYS_memfd_create,
            l::SYS_io_uring_setup,
            l::SYS_bpf,
            l::SYS_perf_event_open,
            l::SYS_userfaultfd,
            l::SYS_keyctl,
            l::SYS_mount,
            l::SYS_unshare,
            l::SYS_clone3,
        ] {
            assert!(!allows(&p, c, [0; 6]), "{c}");
        }
    }

    #[test]
    fn what_unpacks_has_no_files() {
        use libc as l;
        let p = calls(Kind::Unpack).unwrap();
        assert!(allows(&p, l::SYS_recvmsg, [0; 6]) && allows(&p, l::SYS_write, [0; 6]));
        for c in [
            l::SYS_openat,
            l::SYS_open,
            l::SYS_stat,
            l::SYS_statx,
            l::SYS_getdents64,
            l::SYS_readlinkat,
            l::SYS_pwrite64,
            l::SYS_ftruncate,
            l::SYS_socket,
            l::SYS_execve,
        ] {
            assert!(!allows(&p, c, [0; 6]), "{c}");
        }
    }
}
