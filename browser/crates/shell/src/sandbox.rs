//! What a page process cannot do. It is closed from inside, before reading the first byte of the page, and cannot be
//! opened again. There are three independent walls, in case one is missing in this kernel:
//!
//! 1. Its own namespaces: without network cards, nor other processes' memory queues.
//! 2. Landlock: of the whole disk, only reading the fonts of the system.
//! 3. A list of the few system calls it needs. Running programs, opening sockets or looking at other processes are not
//!    in it.
use landlock::{
    ABI, Access, AccessFs, AccessNet, CompatLevel, Compatible, PathBeneath, PathFd, Ruleset,
    RulesetAttr, RulesetCreatedAttr, Scope,
};
use rustix::{
    process::{DumpableBehavior, Resource, Rlimit, setrlimit},
    thread::UnshareFlags,
};
use seccompiler::{
    BpfProgram, SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter,
    SeccompRule,
};
use std::{collections::BTreeMap, error::Error};

const FONTS: &[&str] = &["/usr/share/fonts", "/usr/local/share/fonts"];
/// Memory of a page. If it asks for more, that page closes and not the whole system.
const MEMORY: u64 = 1 << 30;

/// Which walls are up. Without the last two nothing is opened.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Walls {
    pub namespaces: bool,
    pub files: bool,
    pub calls: bool,
}

pub fn close() -> Result<Walls, Box<dyn Error>> {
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
    limit(Resource::Data, MEMORY)?;
    limit(Resource::Nofile, 64)?;
    rustix::process::set_dumpable_behavior(DumpableBehavior::NotDumpable)?;
    rustix::thread::set_no_new_privs(true)?;
    // Some systems do not let users make them: the other two walls are enough for the same.
    #[expect(
        deprecated,
        reason = "its danger is with several threads, and here there is still only one"
    )]
    let own = rustix::thread::unshare(
        UnshareFlags::NEWUSER | UnshareFlags::NEWNET | UnshareFlags::NEWIPC | UnshareFlags::NEWUTS,
    );
    w.namespaces = own.is_ok();
    w.files = files()?;
    let program: BpfProgram = calls()?;
    seccompiler::apply_filter(&program)?;
    w.calls = true;
    Ok(w)
}

fn files() -> Result<bool, Box<dyn Error>> {
    let abi = ABI::V6;
    let mut rules = Ruleset::default()
        .set_compatibility(CompatLevel::BestEffort)
        .handle_access(AccessFs::from_all(abi))?
        .handle_access(AccessNet::from_all(abi))?
        .scope(Scope::from_all(abi))?
        .create()?;
    for f in FONTS {
        if let Ok(fd) = PathFd::new(f) {
            rules = rules.add_rule(PathBeneath::new(fd, AccessFs::from_read(abi)))?;
        }
    }
    Ok(rules.restrict_self()?.ruleset != landlock::RulesetStatus::NotEnforced)
}

fn calls() -> Result<BpfProgram, Box<dyn Error>> {
    use libc as l;
    let mut free = vec![
        // The socket and the shared memory it already has.
        l::SYS_read,
        l::SYS_write,
        l::SYS_readv,
        l::SYS_writev,
        l::SYS_pread64,
        l::SYS_pwrite64,
        l::SYS_recvfrom,
        l::SYS_sendto,
        l::SYS_recvmsg,
        l::SYS_sendmsg,
        l::SYS_shutdown,
        l::SYS_ppoll,
        l::SYS_close,
        l::SYS_ftruncate,
        l::SYS_lseek,
        l::SYS_fcntl,
        // The fonts. Landlock says which files.
        l::SYS_openat,
        l::SYS_fstat,
        l::SYS_newfstatat,
        l::SYS_statx,
        l::SYS_getdents64,
        l::SYS_readlinkat,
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
        l::SYS_tgkill,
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
    free.extend([
        l::SYS_poll,
        l::SYS_open,
        l::SYS_stat,
        l::SYS_lstat,
        l::SYS_readlink,
    ]);
    let mut rules: BTreeMap<i64, Vec<SeccompRule>> =
        free.into_iter().map(|c| (c, vec![])).collect();
    // Memory yes, but never memory that can be executed.
    let not_executable = || {
        let c = SeccompCondition::new(
            2,
            SeccompCmpArgLen::Dword,
            SeccompCmpOp::MaskedEq(l::PROT_EXEC as u64),
            0,
        )?;
        SeccompRule::new(vec![c])
    };
    for c in [l::SYS_mmap, l::SYS_mprotect] {
        rules.insert(c, vec![not_executable()?]);
    }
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
