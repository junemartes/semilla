//! The sandbox of a check build (design 27, invariant I5).
//!
//! A check build runs code of the change set: a build script, a proc macro. The sandbox has
//! three limits for this code:
//!
//! - **The write limit.** The build writes only the paths of the write list: the cargo target
//!   folder of the build and the folder of the MIR records.
//! - **The read limit.** The build reads only the paths of the read list: the write list, the
//!   build folder, the toolchain folder, the registry and the git folders of the cargo home, the
//!   system folders of the compiler and the linker, and the MIR driver. It does not read the
//!   repository folder, the home folder, `/proc`, or `/sys`.
//! - **The network limit.** The build makes no socket: no TCP, no UDP, no raw socket, no
//!   netlink, no UNIX socket. It gets no open file of Semilla, so it gets no socket of Semilla.
//!   A program that only gets files for a build can have a part of the network: [`Network::Https`].
//!
//! The write limit and the read limit use Landlock, a security module of the Linux kernel. The
//! network limit uses a seccomp filter. The two need no special right. Each process that the
//! build starts has the same limits, and a process cannot remove them.
//!
//! The sandbox has no effect on Semilla: it starts in the launcher process (see [`Launcher`]), before `cargo` starts.
//! The state of the sandbox is a property of the machine and of `SEMILLA_NO_SANDBOX`. A limit
//! that the machine cannot give is missing for each build of the process, and each result names
//! each missing limit. A sandbox that the machine can give, and that fails to start, stops the
//! build: a build never runs with fewer limits than [`missing`] says.

mod launch;
mod open;

use launch::Plan;
pub use launch::{BuildCommand, Launcher};
pub use open::{OpenChild, OpenCommand};
use std::path::PathBuf;

/// One protection of the sandbox.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Limit {
    Write,
    Read,
    Network,
}

impl Limit {
    /// The name of the limit in an output.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Limit::Write => "the write limit",
            Limit::Read => "the read limit",
            Limit::Network => "the network limit",
        }
    }
}

/// The limits that each build of this process does not have, with the cause.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Missing {
    /// The missing limits, in the order write, read, network. The list is not empty.
    pub limits: Vec<Limit>,
    /// Why the limits are missing.
    pub cause: String,
}

impl Missing {
    /// The names of the missing limits: "the write limit, the read limit, and the network limit".
    #[must_use]
    pub fn names(&self) -> String {
        let names: Vec<&str> = self.limits.iter().map(|limit| limit.name()).collect();
        match names.as_slice() {
            [] => String::new(),
            [one] => one.to_string(),
            [first, second] => format!("{first} and {second}"),
            [first @ .., last] => format!("{}, and {last}", first.join(", ")),
        }
    }

    /// The line that each result shows when a build ran with a missing limit. The line names
    /// each missing limit.
    #[must_use]
    pub fn line(&self) -> String {
        let (kind, verb) = if self.limits.len() == 3 {
            ("no", "are")
        } else {
            ("a partial", if self.limits.len() == 1 { "is" } else { "are" })
        };
        format!(
            "the build ran with {kind} sandbox: {} {verb} missing ({}). A build script or a proc macro of this change set can change the result",
            self.names(),
            self.cause
        )
    }

    /// The state in one clause: "the network limit is missing (the cause)" (batch 5w, D5).
    #[must_use]
    pub fn state(&self) -> String {
        format!(
            "{} {} missing ({})",
            self.names(),
            if self.limits.len() == 1 { "is" } else { "are" },
            self.cause
        )
    }

    /// The short text of the state for a cache key.
    #[must_use]
    pub fn key(&self) -> String {
        self.limits.iter().map(|limit| limit.name()).collect::<Vec<_>>().join("+")
    }
}

/// The start of [`Missing::line`] for a build with no limit.
pub const NO_SANDBOX: &str = "the build ran with no sandbox";

/// True if `SEMILLA_NO_SANDBOX` is set to a text that is not empty.
fn variable() -> bool {
    std::env::var_os("SEMILLA_NO_SANDBOX").is_some_and(|value| !value.is_empty())
}

/// The limits that each build of this process does not have, or `None` for the full sandbox.
/// The answer is the same for the whole time of the process.
pub fn missing() -> Option<Missing> {
    static STATE: std::sync::OnceLock<Option<Missing>> = std::sync::OnceLock::new();
    STATE
        .get_or_init(|| {
            if variable() {
                return Some(Missing {
                    limits: vec![Limit::Write, Limit::Read, Limit::Network],
                    cause: "the variable SEMILLA_NO_SANDBOX is set".into(),
                });
            }
            machine()
        })
        .clone()
}

/// The limits that this machine cannot give, or `None`. `SEMILLA_NO_SANDBOX` has no effect.
fn machine() -> Option<Missing> {
    let mut limits = Vec::new();
    let mut causes = Vec::new();
    if let Err(cause) = imp::abi() {
        limits.extend([Limit::Write, Limit::Read]);
        causes.push(cause);
    }
    if let Err(cause) = imp::filter_support() {
        limits.push(Limit::Network);
        causes.push(cause);
    }
    causes.dedup();
    (!limits.is_empty()).then(|| Missing {
        limits,
        cause: causes.join("; "),
    })
}

/// Why this machine cannot make the full sandbox, or `None`. The check makes no build.
#[must_use]
pub fn check() -> Option<String> {
    machine().map(|missing| format!("{} missing: {}", missing.names(), missing.cause))
}

/// The part of the network that a program of the sandbox can use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Network {
    #[default]
    None,
    /// Connections to the port of HTTPS. This is for a program that gets files and runs no code of
    /// the change set. The program also asks for the addresses of names, with UDP. It reaches no
    /// other program of this computer through a UNIX socket.
    Https,
}

/// The answer to a program that asks for a process group of its own. No answer gives it one: the end
/// of a run stops each process of the first group.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OwnGroup {
    /// An error.
    #[default]
    Refused,
    /// No error, and no effect. This is for a known program that does not continue after an error.
    Ignored,
}

/// The paths that a check build can use.
#[derive(Debug, Default)]
pub struct Sandbox {
    /// The folders that the build can change in full. It can also read them.
    pub folders: Vec<PathBuf>,
    /// The files that the build can read, write, and truncate. It cannot remove them.
    pub files: Vec<PathBuf>,
    /// The folders and the files that the build can read, and the programs that it can start.
    /// A path that does not exist has no rule. The system folders of [`SYSTEM_READ`] are
    /// always on the list.
    pub read: Vec<PathBuf>,
    pub network: Network,
    pub own_group: OwnGroup,
}

/// The system paths that each build can read: the programs and the libraries of the compiler
/// and the linker, the cache of the dynamic loader, and three devices with no data of the user.
pub const SYSTEM_READ: [&str; 9] = [
    "/usr",
    "/lib",
    "/lib64",
    "/bin",
    "/sbin",
    "/etc/ld.so.cache",
    "/dev/urandom",
    "/dev/random",
    "/dev/zero",
];

impl Sandbox {
    /// The command that runs `program` in the sandbox: each limit that [`missing`] does not
    /// name. The command starts the launcher (see [`Launcher`]), and the launcher starts
    /// `program`. An error means that a limit cannot start or that no launcher exists.
    ///
    /// # Errors
    /// Returns the cause when a limit cannot start or when no launcher is found.
    pub fn command(&self, program: impl AsRef<std::ffi::OsStr>) -> Result<BuildCommand, String> {
        Ok(BuildCommand::new(&Launcher::find()?, &self.plan()?, program.as_ref()))
    }

    /// The set-up of a process of this sandbox: each limit that [`missing`] does not name.
    fn plan(&self) -> Result<Plan, String> {
        let missing = missing().map_or_default(|missing| missing.limits);
        let landlock = if missing.contains(&Limit::Write) {
            None
        } else {
            Some(imp::landlock(self)?)
        };
        let filter = (!missing.contains(&Limit::Network)).then_some(self.network);
        if filter.is_some() {
            imp::filter_support()?;
        }
        Ok(Plan {
            landlock,
            filter,
            own_group: self.own_group,
            open: false,
        })
    }
}

/// The fixed search path of a build for programs: the programs of the toolchain, then the
/// system folders. No folder of the user and no folder of the repository is in it.
#[must_use]
pub fn build_path(toolchain_bin: &std::path::Path) -> std::ffi::OsString {
    let mut path = toolchain_bin.as_os_str().to_os_string();
    path.push(":/usr/local/bin:/usr/bin:/bin");
    path
}

#[cfg(target_os = "linux")]
mod imp {
    use super::launch::{Landlock, Rule};
    use super::{Network, OwnGroup, Sandbox};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    // The access rights of Landlock for files (linux/landlock.h).
    const EXECUTE: u64 = 1 << 0;
    const WRITE_FILE: u64 = 1 << 1;
    const READ_FILE: u64 = 1 << 2;
    const READ_DIR: u64 = 1 << 3;
    const REMOVE_DIR: u64 = 1 << 4;
    const REMOVE_FILE: u64 = 1 << 5;
    const MAKE_CHAR: u64 = 1 << 6;
    const MAKE_DIR: u64 = 1 << 7;
    const MAKE_REG: u64 = 1 << 8;
    const MAKE_SOCK: u64 = 1 << 9;
    const MAKE_FIFO: u64 = 1 << 10;
    const MAKE_BLOCK: u64 = 1 << 11;
    const MAKE_SYM: u64 = 1 << 12;
    const REFER: u64 = 1 << 13;
    const TRUNCATE: u64 = 1 << 14;
    /// Each right that changes a file or a folder.
    const ALL_WRITES: u64 =
        WRITE_FILE | REMOVE_DIR | REMOVE_FILE | MAKE_CHAR | MAKE_DIR | MAKE_REG | MAKE_SOCK | MAKE_FIFO | MAKE_BLOCK | MAKE_SYM | REFER | TRUNCATE;
    /// Each right that reads a file or a folder, or starts a program.
    const ALL_READS: u64 = EXECUTE | READ_FILE | READ_DIR;
    /// The write rights that apply to a file that is not a folder.
    const FILE_WRITES: u64 = WRITE_FILE | TRUNCATE;
    /// The read rights that apply to a file that is not a folder.
    const FILE_READS: u64 = EXECUTE | READ_FILE;
    // The access rights of Landlock for the network (version 4).
    const NET_BIND_TCP: u64 = 1 << 0;
    const NET_CONNECT_TCP: u64 = 1 << 1;
    const CREATE_RULESET_VERSION: u32 = 1;
    const RULE_PATH_BENEATH: libc::c_int = 1;
    const RULE_NET_PORT: libc::c_int = 2;
    const HTTPS: u64 = 443;

    #[repr(C)]
    struct RulesetAttr {
        handled_access_fs: u64,
        handled_access_net: u64,
    }

    #[repr(C, packed)]
    struct PathBeneathAttr {
        allowed_access: u64,
        parent_fd: i32,
    }

    #[repr(C)]
    struct NetPortAttr {
        allowed_access: u64,
        port: u64,
    }

    /// The Landlock version of the kernel. The sandbox needs version 3: that version can stop a
    /// truncate of a file.
    pub(super) fn abi() -> Result<i64, String> {
        // SAFETY: the call reads no memory (a null pointer with the size 0 asks for the version).
        let version = unsafe {
            libc::syscall(
                libc::SYS_landlock_create_ruleset,
                std::ptr::null::<RulesetAttr>(),
                0usize,
                CREATE_RULESET_VERSION,
            )
        };
        if version < 0 {
            return Err(format!("the kernel has no Landlock ({})", std::io::Error::last_os_error()));
        }
        if version < 3 {
            return Err(format!(
                "the kernel has Landlock version {version}, and the sandbox needs version 3 (Linux 6.2)"
            ));
        }
        Ok(version)
    }

    /// The rules of the write limit and the read limit of a sandbox. The function makes each
    /// folder of the write list. A path of the read list that does not exist needs no rule.
    pub(super) fn landlock(sandbox: &Sandbox) -> Result<Landlock, String> {
        // Landlock version 4 (Linux 6.7) can stop TCP: the rule set handles `bind` and `connect`,
        // and with no rule for a port, each TCP `bind` and each TCP `connect` fails. This is a
        // second barrier for a build with no network, whose limit is the seccomp filter. For a
        // program with a part of the network, only this rule set knows the port.
        let net = if abi()? >= 4 { NET_BIND_TCP | NET_CONNECT_TCP } else { 0 };
        let rule = |access: u64, path: &Path| Rule {
            access,
            path: path.to_path_buf(),
        };
        let folders = sandbox
            .folders
            .iter()
            .map(|folder| {
                std::fs::create_dir_all(folder).map_err(|error| format!("the sandbox cannot make {} ({error})", folder.display()))?;
                Ok(rule(ALL_WRITES | ALL_READS, folder))
            })
            .collect::<Result<Vec<Rule>, String>>()?;
        let files = sandbox
            .files
            .iter()
            .filter(|file| file.is_file())
            .map(|file| rule(FILE_WRITES | FILE_READS, file));
        // A program writes its unused output to `/dev/null`.
        let null = rule(FILE_WRITES | READ_FILE, Path::new("/dev/null"));
        let system = super::SYSTEM_READ.iter().map(|path| Path::new(*path));
        // The rule is for the real file.
        let read = sandbox.read.iter().map(std::path::PathBuf::as_path).chain(system).filter_map(|path| {
            std::fs::metadata(path)
                .ok()
                .map(|meta| rule(if meta.is_dir() { ALL_READS } else { FILE_READS }, path))
        });
        Ok(Landlock {
            net,
            port: (net != 0 && sandbox.network == Network::Https).then_some(HTTPS),
            rules: folders.into_iter().chain(files).chain([null]).chain(read).collect(),
        })
    }

    /// A Landlock rule set of the launcher.
    pub(super) struct Ruleset(OwnedFd);

    impl Ruleset {
        /// The rule set with each rule of `landlock`.
        pub(super) fn make(landlock: &Landlock) -> Result<Ruleset, String> {
            let attr = RulesetAttr {
                handled_access_fs: ALL_WRITES | ALL_READS,
                handled_access_net: landlock.net,
            };
            // SAFETY: `attr` lives until the call returns, and the size is the size of the struct.
            let fd = unsafe {
                libc::syscall(
                    libc::SYS_landlock_create_ruleset,
                    &raw const attr,
                    std::mem::size_of::<RulesetAttr>(),
                    0u32,
                )
            };
            if fd < 0 {
                return Err(format!(
                    "the kernel cannot make a Landlock rule set ({})",
                    std::io::Error::last_os_error()
                ));
            }
            let fd = i32::try_from(fd).expect("a file descriptor fits in i32");
            // SAFETY: `fd` is a new descriptor that this function owns.
            let ruleset = Ruleset(unsafe { OwnedFd::from_raw_fd(fd) });
            landlock.rules.iter().try_for_each(|rule| ruleset.add(rule))?;
            landlock.port.map_or(Ok(()), |port| ruleset.add_port(port))?;
            Ok(ruleset)
        }

        /// Lets the process connect to a port.
        fn add_port(&self, port: u64) -> Result<(), String> {
            let attr = NetPortAttr {
                allowed_access: NET_CONNECT_TCP,
                port,
            };
            // SAFETY: `attr` lives until the call returns, and the kernel reads only its bytes.
            let result = unsafe { libc::syscall(libc::SYS_landlock_add_rule, self.0.as_raw_fd(), RULE_NET_PORT, &raw const attr, 0u32) };
            check(result, "add the rule for the port of HTTPS")
        }

        fn add(&self, rule: &Rule) -> Result<(), String> {
            let path = &rule.path;
            let text = std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|_| format!("the path {} has a NUL byte", path.display()))?;
            // SAFETY: `text` is a valid C string. The call opens the path and reads no file data.
            let fd = unsafe { libc::open(text.as_ptr(), libc::O_PATH | libc::O_CLOEXEC) };
            if fd < 0 {
                return Err(format!(
                    "the sandbox cannot open {} ({})",
                    path.display(),
                    std::io::Error::last_os_error()
                ));
            }
            // SAFETY: `fd` is a new descriptor that this function owns.
            let parent = unsafe { OwnedFd::from_raw_fd(fd) };
            let attr = PathBeneathAttr {
                allowed_access: rule.access,
                parent_fd: parent.as_raw_fd(),
            };
            // SAFETY: `attr` lives until the call returns, and the kernel reads only its bytes.
            let result = unsafe { libc::syscall(libc::SYS_landlock_add_rule, self.0.as_raw_fd(), RULE_PATH_BENEATH, &raw const attr, 0u32) };
            if result < 0 {
                return Err(format!(
                    "the sandbox cannot add the rule for {} ({})",
                    path.display(),
                    std::io::Error::last_os_error()
                ));
            }
            Ok(())
        }

        /// Puts this process in the rule set. Each process that it starts stays in it.
        pub(super) fn restrict(&self) -> Result<(), String> {
            // SAFETY: the call reads no memory. The descriptor is a rule set of this process.
            let result = unsafe { libc::syscall(libc::SYS_landlock_restrict_self, self.0.as_raw_fd(), 0u32) };
            check(result, "start the Landlock rule set")
        }
    }

    /// The error of a set-up call that gives a negative result.
    fn check(result: impl Into<i64>, what: &str) -> Result<(), String> {
        if result.into() < 0 {
            return Err(format!("the sandbox cannot {what} ({})", std::io::Error::last_os_error()));
        }
        Ok(())
    }

    /// No program of this process gets new privileges (a set-user-ID program runs with the
    /// rights of the user). Landlock and seccomp need this for a process with no special right.
    pub(super) fn no_new_privileges() -> Result<(), String> {
        // SAFETY: the call changes a flag of this process and reads no memory.
        check(unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) }, "set no new privileges")
    }

    /// Each open file except the three standard ones closes at the `exec`: the build gets no open
    /// file of Semilla, and an open socket of Semilla would pass the filter. The call needs Linux
    /// 5.11, which is older than each kernel with the Landlock version of the sandbox.
    pub(super) fn close_files() -> Result<(), String> {
        // SAFETY: the call sets a flag on the descriptors of this process and reads no memory.
        check(
            unsafe { libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, CLOSE_RANGE_CLOEXEC) },
            "close the open files",
        )
    }

    /// Installs the seccomp filter of the network limit on this process.
    pub(super) fn install_filter(network: Network, own_group: OwnGroup) -> Result<(), String> {
        let filter = filter(network, own_group);
        // The kernel takes the length of the filter program as a `c_ushort`.
        let program = Program {
            len: libc::c_ushort::try_from(filter.len()).expect("the filter program has fewer than 65536 instructions"),
            filter: filter.as_ptr(),
        };
        // SAFETY: `program` and `filter` live until the call returns. The kernel copies the program.
        check(
            unsafe { libc::prctl(libc::PR_SET_SECCOMP, SECCOMP_MODE_FILTER, &raw const program, 0, 0) },
            "install the seccomp filter",
        )
    }

    /// The start signal of the launcher: `null` replaces the start pipe on the standard input, so
    /// the parent sees no reader of the pipe.
    pub(super) fn start_signal(null: &std::fs::File) -> Result<(), String> {
        // SAFETY: the two descriptors are open: `null` is a file of this function's caller, and
        // the standard input is the start pipe.
        check(unsafe { libc::dup2(null.as_raw_fd(), libc::STDIN_FILENO) }, "give the start signal")
    }

    // The seccomp filter (linux/seccomp.h, linux/filter.h, linux/audit.h).
    const SECCOMP_MODE_FILTER: libc::c_ulong = 2;
    const RET_ALLOW: u32 = 0x7fff_0000;
    const RET_ERRNO: u32 = 0x0005_0000;
    const LOAD_WORD: u16 = 0x20; // BPF_LD | BPF_W | BPF_ABS
    const JUMP_EQUAL: u16 = 0x15; // BPF_JMP | BPF_JEQ | BPF_K
    #[cfg(target_arch = "x86_64")]
    const JUMP_GREATER_EQUAL: u16 = 0x35; // BPF_JMP | BPF_JGE | BPF_K
    const RETURN: u16 = 0x06; // BPF_RET | BPF_K
    #[cfg(target_arch = "x86_64")]
    const ARCH: Option<u32> = Some(0xC000_003E); // AUDIT_ARCH_X86_64
    #[cfg(target_arch = "aarch64")]
    const ARCH: Option<u32> = Some(0xC000_00B7); // AUDIT_ARCH_AARCH64
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    const ARCH: Option<u32> = None;
    const CLOSE_RANGE_CLOEXEC: libc::c_uint = 4;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Instruction {
        code: u16,
        jt: u8,
        jf: u8,
        k: u32,
    }

    impl Instruction {
        /// The call ends with this error number, and the kernel does not run it. The number 0 is the
        /// answer of a call with no error.
        fn answer(error: libc::c_int) -> Self {
            Instruction {
                code: RETURN,
                jt: 0,
                jf: 0,
                k: RET_ERRNO | error.cast_unsigned(),
            }
        }
    }

    #[repr(C)]
    struct Program {
        len: libc::c_ushort,
        filter: *const Instruction,
    }

    /// The system calls that make a connection or wait for one.
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    const SOCKETS: [libc::c_long; 6] = [
        libc::SYS_socket,
        libc::SYS_connect,
        libc::SYS_bind,
        libc::SYS_listen,
        libc::SYS_accept,
        libc::SYS_accept4,
    ];
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    const SOCKETS: [libc::c_long; 0] = [];

    /// The other system calls that the filter stops. The first group is `io_uring`: it can do the
    /// calls of [`SOCKETS`] with no system call that a filter sees. The second group reaches a
    /// process of the user through an object of the kernel that has no file path. The last group
    /// moves a process out of the process group of the build (see [`super::run_and_stop`]).
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    const STOPPED: [libc::c_long; 14] = [
        libc::SYS_io_uring_setup,
        libc::SYS_io_uring_enter,
        libc::SYS_io_uring_register,
        libc::SYS_shmget,
        libc::SYS_msgget,
        libc::SYS_semget,
        libc::SYS_mq_open,
        libc::SYS_add_key,
        libc::SYS_request_key,
        libc::SYS_keyctl,
        libc::SYS_setsid,
        libc::SYS_setpgid,
        libc::SYS_ptrace,
        libc::SYS_process_vm_writev,
    ];
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    const STOPPED: [libc::c_long; 0] = [];

    /// Why this machine has no seccomp filter for the network limit, or `Ok`.
    pub(super) fn filter_support() -> Result<(), String> {
        if ARCH.is_none() {
            return Err("the network limit supports only x86_64 and aarch64".into());
        }
        // SAFETY: the call has a null pointer for the filter. A kernel with seccomp filters
        // reads the pointer and gives EFAULT. It installs no filter.
        let result = unsafe { libc::prctl(libc::PR_SET_SECCOMP, SECCOMP_MODE_FILTER, std::ptr::null::<Program>(), 0, 0) };
        let error = std::io::Error::last_os_error();
        if result == -1 && error.raw_os_error() == Some(libc::EFAULT) {
            return Ok(());
        }
        Err(format!("the kernel has no seccomp filter ({error})"))
    }

    /// The filter program: a system call of the list fails with `EPERM`, and each system call of
    /// a different architecture fails with `EPERM` (the 32-bit entry and the x32 numbers on
    /// x86_64, the 32-bit entry on aarch64). Each other system call continues.
    fn filter(network: Network, own_group: OwnGroup) -> Vec<Instruction> {
        let deny = Instruction::answer(libc::EPERM);
        let mut program = vec![
            // The architecture of the system call (offset 4 of `seccomp_data`).
            Instruction {
                code: LOAD_WORD,
                jt: 0,
                jf: 0,
                k: 4,
            },
            Instruction {
                code: JUMP_EQUAL,
                jt: 1,
                jf: 0,
                k: ARCH.unwrap_or(0),
            },
            deny,
            // The number of the system call (offset 0).
            Instruction {
                code: LOAD_WORD,
                jt: 0,
                jf: 0,
                k: 0,
            },
        ];
        // The x32 numbers have the same architecture value as x86_64, and the bit 30.
        #[cfg(target_arch = "x86_64")]
        program.extend([
            Instruction {
                code: JUMP_GREATER_EQUAL,
                jt: 0,
                jf: 1,
                k: 0x4000_0000,
            },
            deny,
        ]);
        let sockets = SOCKETS.into_iter().filter(|_| network == Network::None);
        for number in sockets.chain(STOPPED) {
            program.extend([
                Instruction {
                    code: JUMP_EQUAL,
                    jt: 0,
                    jf: 1,
                    k: u32::try_from(number).expect("a system call number fits in u32"),
                },
                if number == libc::SYS_setpgid && own_group == OwnGroup::Ignored {
                    Instruction::answer(0)
                } else {
                    deny
                },
            ]);
        }
        // `socketpair` continues only for the family `AF_UNIX` (the first argument, offset 16).
        // The standard library of Rust uses such a pair to start a process, and cargo needs
        // that. The pair has no name: it connects only processes of the build.
        //
        // With a part of the network, `socket` continues only for the two families of the
        // internet. A UNIX socket would reach a program of the user, for example an agent with keys,
        // and no rule of Landlock stops that.
        #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
        program.extend(
            [
                (libc::SYS_socketpair, [libc::AF_UNIX, libc::AF_UNIX]),
                (libc::SYS_socket, [libc::AF_INET, libc::AF_INET6]),
            ]
            .into_iter()
            .flat_map(|(number, [first, second])| {
                [
                    Instruction {
                        code: JUMP_EQUAL,
                        jt: 0,
                        jf: 5,
                        k: u32::try_from(number).expect("a system call number fits in u32"),
                    },
                    Instruction {
                        code: LOAD_WORD,
                        jt: 0,
                        jf: 0,
                        k: 16,
                    },
                    Instruction {
                        code: JUMP_EQUAL,
                        jt: 2,
                        jf: 0,
                        k: first.cast_unsigned(),
                    },
                    Instruction {
                        code: JUMP_EQUAL,
                        jt: 1,
                        jf: 0,
                        k: second.cast_unsigned(),
                    },
                    deny,
                    // The family is not a system call number for the instructions after this one.
                    Instruction {
                        code: RETURN,
                        jt: 0,
                        jf: 0,
                        k: RET_ALLOW,
                    },
                ]
            }),
        );
        program.push(Instruction {
            code: RETURN,
            jt: 0,
            jf: 0,
            k: RET_ALLOW,
        });
        program
    }
}

#[cfg(target_os = "linux")]
mod group {
    use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command};
    use std::time::Duration;

    /// The build gets its own process group, so `wait_and_stop` can stop the whole group with
    /// one signal. The spawn sets the group: it needs no code in the child.
    pub(super) fn start(command: &mut Command) {
        command.process_group(0);
    }

    /// The launcher part of the group: `PR_SET_PDEATHSIG` stops the build if the Semilla thread
    /// that starts it stops first.
    pub(super) fn enter() {
        // SAFETY: the call changes a flag of this process and reads no memory.
        unsafe {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0);
        }
    }

    /// The guard part of the group (see [`super::open`]): `SIGTERM` stops the group, and the guard
    /// gets `SIGTERM` when the Semilla thread that starts it stops. `parent` is the process of that
    /// thread.
    pub(super) fn guard(parent: u32) -> Result<(), String> {
        extern "C" fn stop_group(_: libc::c_int) {
            // SAFETY: `kill` is safe in a signal handler. The number 0 names the group of the guard.
            unsafe {
                libc::kill(0, libc::SIGKILL);
            }
        }
        let handler: extern "C" fn(libc::c_int) = stop_group;
        // SAFETY: the calls set a handler and a flag of this process and read no memory. The
        // process has one thread.
        let now = unsafe {
            libc::signal(libc::SIGTERM, handler as libc::sighandler_t);
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM, 0, 0, 0);
            libc::getppid()
        };
        // A parent that stops before the `prctl` call gives no signal.
        if u32::try_from(now) == Ok(parent) {
            Ok(())
        } else {
            Err("Semilla stopped before the start of the program".into())
        }
    }

    /// Waits until the launcher gives the start signal (the start pipe has no reader), or until
    /// `limit` ends. True for the start signal.
    pub(super) fn wait_start(pipe: &std::process::ChildStdin, limit: Duration) -> bool {
        // With no event asked, the wait ends at `POLLERR`: the pipe has no reader.
        wait_event(std::os::fd::AsFd::as_fd(pipe), 0, limit)
    }

    /// Waits until `child` ends, or until `limit` ends. True for the end of the child. The child
    /// stays in the process table until the caller reads its state.
    pub(super) fn ends_within(child: &mut Child, limit: Duration) -> std::io::Result<bool> {
        // SAFETY: the call makes a descriptor for the child of this process and reads no memory.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, child.id(), 0u32) };
        let Ok(fd @ 0..) = i32::try_from(fd) else {
            return Err(std::io::Error::last_os_error());
        };
        // SAFETY: `fd` is a new descriptor that this function owns.
        let process = unsafe { OwnedFd::from_raw_fd(fd) };
        Ok(wait_event(std::os::fd::AsFd::as_fd(&process), libc::POLLIN, limit))
    }

    /// Waits until `fd` has one of `events` or an error, or until `limit` ends. False for the
    /// time limit.
    fn wait_event(fd: BorrowedFd<'_>, events: libc::c_short, limit: Duration) -> bool {
        let millis = libc::c_int::try_from(limit.as_millis()).unwrap_or(libc::c_int::MAX);
        let mut poll = libc::pollfd {
            fd: fd.as_raw_fd(),
            events,
            revents: 0,
        };
        // SAFETY: `poll` is one valid entry for the call. A signal starts the wait again.
        let mut once = || unsafe { libc::poll(&raw mut poll, 1, millis) };
        std::iter::repeat_with(&mut once)
            .find(|&result| result >= 0 || std::io::Error::last_os_error().raw_os_error() != Some(libc::EINTR))
            .is_some_and(|result| result > 0)
    }

    /// Stops each process of the group of `leader`.
    pub(super) fn stop(leader: u32) {
        let group = libc::pid_t::try_from(leader).expect("a process id fits in pid_t");
        // SAFETY: `kill` with a negative number sends the signal to each process of the group.
        unsafe {
            libc::kill(-group, libc::SIGKILL);
        }
    }

    /// Waits until the leader of the group ends, and then stops each process of the group. The
    /// leader stays in the process table until the caller reads its state, so no new process
    /// can get the number of the group before the signal.
    pub(super) fn wait_and_stop(leader: u32) {
        // SAFETY: `waitid` with `WNOWAIT` reads the state of the child of this process and does
        // not remove it.
        unsafe {
            let mut info: libc::siginfo_t = std::mem::zeroed();
            while libc::waitid(libc::P_PID, leader as libc::id_t, &raw mut info, libc::WEXITED | libc::WNOWAIT) != 0 {
                if std::io::Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
                    break;
                }
            }
        }
        // The signal goes to `cargo`, each `rustc`, each build script, and each child of them.
        // The seccomp filter stops `setsid` and `setpgid`, so no process of the build leaves the
        // group.
        stop(leader);
    }
}

#[cfg(not(target_os = "linux"))]
mod group {
    pub fn start(_command: &mut std::process::Command) {}

    pub fn enter() {}

    pub fn guard(_parent: u32) -> Result<(), String> {
        Ok(())
    }

    pub fn wait_start(_pipe: &std::process::ChildStdin, _limit: std::time::Duration) -> bool {
        true
    }

    pub fn ends_within(child: &mut std::process::Child, limit: std::time::Duration) -> std::io::Result<bool> {
        let started = std::time::Instant::now();
        std::iter::repeat_with(|| {
            std::thread::sleep(std::time::Duration::from_millis(20));
            child.try_wait().map(|status| status.is_some())
        })
        .find(|ended| !matches!(ended, Ok(false)) || started.elapsed() >= limit)
        .unwrap_or(Ok(false))
    }

    pub fn stop(_leader: u32) {}

    pub fn wait_and_stop(_leader: u32) {}
}

impl BuildCommand {
    /// Starts the launcher in its own process group. The standard input of the launcher is the
    /// start pipe, and the standard output and the standard error are pipes.
    fn spawn_group(&mut self) -> std::io::Result<std::process::Child> {
        group::start(self);
        self.stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
    }

    /// Waits for the start signal of the launcher. At the time limit, the function stops the
    /// group, and the error names the program.
    fn wait_start(&self, child: &mut std::process::Child) -> std::io::Result<()> {
        let pipe = child.stdin.take().expect("the start pipe is piped");
        if group::wait_start(&pipe, self.start_limit) {
            return Ok(());
        }
        group::stop(child.id());
        Err(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            format!(
                "{} did not start in {} seconds: the launcher {} did not end the set-up of the build",
                std::path::Path::new(&self.program).display(),
                self.start_limit.as_secs(),
                launch::NAME
            ),
        ))
    }
}

/// The output of a build, or the error of a launcher that cannot start the program.
fn launched(output: std::process::Output) -> std::io::Result<std::process::Output> {
    let text = String::from_utf8_lossy(&output.stderr);
    match text.strip_prefix(launch::PREFIX) {
        Some(cause) if output.status.code() == Some(launch::FAILED) => Err(std::io::Error::other(cause.trim_end().to_string())),
        _ => Ok(output),
    }
}

/// Runs a build command to its end, and then stops each process that the build left (batch 5v,
/// part F, rule 3).
///
/// The command gets its own process group. When `cargo` ends, Semilla sends `SIGKILL` to the
/// group. With the network limit, the seccomp filter stops `setsid` and `setpgid`, so each
/// process of the build is in the group at that time. With no network limit, a process that
/// leaves the group continues, and the output names the missing limit.
///
/// # Errors
/// Returns the error of the operating system when the command cannot start or its output cannot
/// be read, the error of the launcher, and the error of a start that does not end in the limit.
pub fn run_and_stop(command: &mut BuildCommand) -> std::io::Result<std::process::Output> {
    run_and_stop_lines(command, &|_| {})
}

/// [R96.2-1] [`run_and_stop`], and each full line of the standard output goes to `line` when the
/// program writes it (the messages of cargo while it builds). The result has the full output,
/// as with `run_and_stop`. A line with no end (the program stopped in it) does not go to `line`.
///
/// # Errors
/// Returns the errors of [`run_and_stop`].
pub fn run_and_stop_lines(command: &mut BuildCommand, line: &(impl Fn(&str) + Sync)) -> std::io::Result<std::process::Output> {
    use std::io::{BufRead, Read};
    let mut child = command.spawn_group()?;
    let (out, err) = (child.stdout.take(), child.stderr.take());
    std::thread::scope(|scope| {
        // A process of the build can hold the output pipes after `cargo` ends. So two threads read
        // the pipes, and this thread waits only for the program, then stops each process that it
        // left.
        let stdout = scope.spawn(move || {
            let mut data = Vec::new();
            if let Some(pipe) = out {
                let mut pipe = std::io::BufReader::new(pipe);
                loop {
                    let start = data.len();
                    match pipe.read_until(b'\n', &mut data) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            if data.ends_with(b"\n") {
                                line(&String::from_utf8_lossy(&data[start..data.len() - 1]));
                            }
                        }
                    }
                }
            }
            data
        });
        let stderr = scope.spawn(move || {
            let mut data = Vec::new();
            if let Some(mut pipe) = err {
                let _ = pipe.read_to_end(&mut data);
            }
            data
        });
        let started = command.wait_start(&mut child);
        group::wait_and_stop(child.id());
        let status = child.wait()?;
        let output = std::process::Output {
            status,
            stdout: stdout.join().unwrap_or_default(),
            stderr: stderr.join().unwrap_or_default(),
        };
        started?;
        launched(output)
    })
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use super::Sandbox;
    use super::launch::Landlock;

    pub fn abi() -> Result<i64, String> {
        Err("Semilla has a sandbox only on Linux (Landlock and seccomp)".into())
    }

    pub fn filter_support() -> Result<(), String> {
        Err("Semilla has a sandbox only on Linux (Landlock and seccomp)".into())
    }

    pub fn landlock(_sandbox: &Sandbox) -> Result<Landlock, String> {
        abi().map(|_| Landlock::default())
    }

    pub fn start_signal(_null: &std::fs::File) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(all(test, target_os = "linux"))]
mod network_tests;
#[cfg(all(test, target_os = "linux"))]
mod open_tests;
#[cfg(all(test, target_os = "linux"))]
mod start_tests;

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    /// True if this machine has the full sandbox and the variable is not set.
    fn full() -> bool {
        match missing() {
            Some(missing) => {
                eprintln!("no full sandbox: {}", missing.line());
                false
            }
            None => true,
        }
    }

    fn shell(dir: &std::path::Path, script: &str, sandbox: &Sandbox) -> std::process::Output {
        let mut command = sandbox.command("/bin/sh").unwrap();
        command.arg("-c").arg(script).current_dir(dir).env_clear().env("PATH", "/usr/bin:/bin");
        run_and_stop(&mut command).unwrap()
    }

    /// A command in the sandbox writes a folder of the allow list, and no other path.
    #[test]
    fn a_command_in_the_sandbox_writes_only_the_allow_list() {
        if !full() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let (open, closed) = (dir.path().join("open"), dir.path().join("closed"));
        std::fs::create_dir_all(&open).unwrap();
        std::fs::create_dir_all(&closed).unwrap();
        std::fs::write(closed.join("old.txt"), "old").unwrap();
        std::fs::write(closed.join("one.txt"), "old").unwrap();
        let script = "echo new > open/a.txt; echo new > closed/a.txt; echo new > closed/old.txt; rm closed/old.txt; mv open/a.txt closed/b.txt; echo new > closed/one.txt; true";
        let output = shell(
            dir.path(),
            script,
            &Sandbox {
                folders: vec![open.clone()],
                files: vec![closed.join("one.txt")],
                ..Sandbox::default()
            },
        );
        assert!(output.status.success());
        assert_eq!(
            std::fs::read_to_string(open.join("a.txt")).unwrap(),
            "new\n",
            "the build writes its folder"
        );
        assert!(!closed.join("a.txt").exists(), "no new file outside the allow list");
        assert!(!closed.join("b.txt").exists(), "no move to a folder outside the allow list");
        assert_eq!(
            std::fs::read_to_string(closed.join("old.txt")).unwrap(),
            "old",
            "no change and no removal of a file outside the allow list"
        );
        assert_eq!(
            std::fs::read_to_string(closed.join("one.txt")).unwrap(),
            "new\n",
            "a file of the allow list is writable"
        );
        // The sandbox is in the child only: this process writes as before.
        std::fs::write(closed.join("parent.txt"), "x").unwrap();
    }

    /// A command in the sandbox reads a path of the read list, and no other path (part C).
    #[test]
    fn a_command_in_the_sandbox_reads_only_the_allow_list() {
        if !full() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let (open, closed, write) = (dir.path().join("open"), dir.path().join("closed"), dir.path().join("write"));
        for folder in [&open, &closed, &write] {
            std::fs::create_dir_all(folder).unwrap();
            std::fs::write(folder.join("a.txt"), "text").unwrap();
        }
        std::fs::write(closed.join("one.txt"), "text").unwrap();
        // Each test prints only "yes" or "no": the content of a file is not in the output.
        let can = |what: &str| format!("if {what} >/dev/null 2>&1; then echo yes; else echo no; fi");
        let script = [
            can("cat open/a.txt"),
            can("cat write/a.txt"),
            can("cat closed/a.txt"),
            can("ls closed"),
            can("cat closed/one.txt"),
            can("cat /proc/self/environ"),
            can("cat /proc/1/cmdline"),
            can("ls /proc"),
            can("ls /sys"),
            can("ls \"$HOME_FOLDER\""),
            can("cat /etc/passwd"),
            can("ls /tmp"),
            can("ls /usr/bin"),
        ]
        .join("; ");
        let mut command = Sandbox {
            folders: vec![write.clone()],
            read: vec![open.clone(), closed.join("one.txt"), closed.join("missing.txt")],
            ..Sandbox::default()
        }
        .command("/bin/sh")
        .unwrap();
        command
            .arg("-c")
            .arg(script)
            .current_dir(dir.path())
            .env_clear()
            .env("PATH", "/usr/bin:/bin");
        // The home folder of the user of the test: the test checks only if a list of it works.
        command.env("HOME_FOLDER", std::env::var_os("HOME").unwrap_or_else(|| "/root".into()));
        let output = run_and_stop(&mut command).unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        let answers: Vec<&str> = text.lines().collect();
        assert_eq!(
            answers,
            ["yes", "yes", "no", "no", "yes", "no", "no", "no", "no", "no", "no", "no", "yes"],
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    /// The Python script that tries each socket kind and prints one line for each one.
    fn network_script(udp: u16, tcp: u16, unix: &std::path::Path, name: &str) -> String {
        format!(
            r#"
import socket, os
def attempt(name, family, kind, target=None, proto=0):
    try:
        s = socket.socket(family, kind, proto)
        if target is not None:
            if kind == socket.SOCK_DGRAM:
                s.sendto(b"x", target)
            else:
                s.connect(target)
        print(name, "open")
    except OSError as error:
        print(name, "stopped", error.errno)
attempt("udp", socket.AF_INET, socket.SOCK_DGRAM, ("127.0.0.1", {udp}))
attempt("tcp", socket.AF_INET, socket.SOCK_STREAM, ("127.0.0.1", {tcp}))
attempt("udp6", socket.AF_INET6, socket.SOCK_DGRAM)
attempt("unix", socket.AF_UNIX, socket.SOCK_STREAM, "{unix}")
attempt("abstract", socket.AF_UNIX, socket.SOCK_STREAM, "\0{name}")
attempt("netlink", socket.AF_NETLINK, socket.SOCK_RAW)
attempt("raw", socket.AF_INET, socket.SOCK_RAW, None, 1)
attempt("pair", socket.AF_UNIX, socket.SOCK_STREAM)
try:
    socket.socketpair(socket.AF_UNIX, socket.SOCK_STREAM)
    print("local pair open")
except OSError as error:
    print("local pair stopped", error.errno)
try:
    socket.socketpair(socket.AF_INET, socket.SOCK_STREAM)
    print("pair open")
except OSError as error:
    print("pair stopped", error.errno)
try:
    os.setsid()
    print("setsid open")
except OSError as error:
    print("setsid stopped", error.errno)
"#,
            unix = unix.display(),
        )
    }

    /// A command in the sandbox makes no socket (part D): no TCP, no UDP, no UNIX socket, no
    /// netlink. A packet for a listener on `127.0.0.1` does not arrive.
    #[test]
    fn a_command_in_the_sandbox_has_no_network() {
        if !full() {
            return;
        }
        let Some(python) = ["/usr/bin/python3", "/bin/python3"]
            .into_iter()
            .find(|path| std::path::Path::new(path).is_file())
        else {
            eprintln!("no python3 on this machine");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let udp = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        udp.set_read_timeout(Some(std::time::Duration::from_millis(300))).unwrap();
        let tcp = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        tcp.set_nonblocking(true).unwrap();
        // The listener has an abstract name: the path of a test folder can be too long for a
        // socket path. The filter stops the `socket` call, so the two name forms get one check.
        let name = format!("semilla-test-{}", std::process::id());
        let address = <std::os::unix::net::SocketAddr as std::os::linux::net::SocketAddrExt>::from_abstract_name(name.as_bytes()).unwrap();
        let unix = std::os::unix::net::UnixListener::bind_addr(&address).unwrap();
        unix.set_nonblocking(true).unwrap();
        let script = network_script(
            udp.local_addr().unwrap().port(),
            tcp.local_addr().unwrap().port(),
            &dir.path().join("socket"),
            &name,
        );
        let mut command = Sandbox {
            read: vec![dir.path().to_path_buf()],
            ..Sandbox::default()
        }
        .command(python)
        .unwrap();
        command.arg("-I").arg("-c").arg(script).current_dir(dir.path()).env_clear();
        let output = run_and_stop(&mut command).unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        let eperm = libc::EPERM;
        // A pair of the family `AF_UNIX` with no name is the one socket that a build can make.
        let expected: Vec<String> = [
            "udp",
            "tcp",
            "udp6",
            "unix",
            "abstract",
            "netlink",
            "raw",
            "pair",
            "local pair",
            "pair",
            "setsid",
        ]
        .iter()
        .map(|name| {
            if *name == "local pair" {
                "local pair open".to_string()
            } else {
                format!("{name} stopped {eperm}")
            }
        })
        .collect();
        assert_eq!(text.lines().collect::<Vec<_>>(), expected, "{}", String::from_utf8_lossy(&output.stderr));
        let mut buffer = [0u8; 8];
        assert!(udp.recv_from(&mut buffer).is_err(), "no UDP packet arrives");
        assert!(tcp.accept().is_err(), "no TCP connection arrives");
        assert!(unix.accept().is_err(), "no UNIX connection arrives");
    }

    /// The filter stops a system call of a different architecture: the 32-bit entry of x86_64
    /// (`int 0x80`). The call is `getpid` (number 20 of the 32-bit table). It gives `-EPERM`.
    #[cfg(target_arch = "x86_64")]
    #[test]
    fn the_filter_stops_a_system_call_of_a_different_architecture() {
        if !full() {
            return;
        }
        if std::env::var_os("SEMILLA_TEST_INT80").is_some() {
            // The child: the filter is active. The exit code says what the 32-bit entry gave.
            let result: i64;
            // SAFETY: `int 0x80` with the number 20 (`getpid` of the 32-bit table) reads no
            // memory. With no 32-bit support in the kernel, the result is `-ENOSYS`.
            unsafe {
                std::arch::asm!("int 0x80", inlateout("rax") 20i64 => result, options(nostack));
            }
            std::process::exit(if result == -i64::from(libc::EPERM) {
                7
            } else if result == -i64::from(libc::ENOSYS) {
                8
            } else {
                9
            });
        }
        let exe = std::env::current_exe().unwrap();
        let folder = exe.parent().unwrap().to_path_buf();
        let read: Vec<PathBuf> = std::env::var_os("LD_LIBRARY_PATH").map_or_default(|paths| std::env::split_paths(&paths).collect());
        let mut command = Sandbox {
            read: read.into_iter().chain([folder]).collect(),
            ..Sandbox::default()
        }
        .command(&exe)
        .unwrap();
        command
            .args([
                "--exact",
                "sandbox::tests::the_filter_stops_a_system_call_of_a_different_architecture",
                "--nocapture",
            ])
            .env("SEMILLA_TEST_INT80", "1");
        let output = run_and_stop(&mut command).unwrap();
        assert_eq!(
            output.status.code(),
            Some(7),
            "the 32-bit entry gives EPERM: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    /// No process of a command continues after the command ends (part F, rule 3): a child that
    /// tries to leave the process group stays in the group, and Semilla stops the group.
    #[test]
    fn no_process_continues_after_the_command() {
        if !full() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        // The child process waits, and then it writes a marker file. `setsid` fails in the
        // sandbox, so the shell runs the command in the same group.
        let script =
            "(setsid sh -c 'sleep 1; echo late > late.txt' || sh -c 'sleep 1; echo late > late.txt') >/dev/null 2>&1 & echo started > started.txt";
        let started = std::time::Instant::now();
        let output = shell(
            dir.path(),
            script,
            &Sandbox {
                folders: vec![dir.path().to_path_buf()],
                ..Sandbox::default()
            },
        );
        assert!(output.status.success());
        assert!(
            started.elapsed() < std::time::Duration::from_millis(900),
            "the command does not wait for the child"
        );
        assert!(dir.path().join("started.txt").exists());
        std::thread::sleep(std::time::Duration::from_millis(1500));
        assert!(!dir.path().join("late.txt").exists(), "the child process does not continue");
    }

    /// The line names each missing limit.
    #[test]
    fn the_line_names_each_missing_limit() {
        let all = Missing {
            limits: vec![Limit::Write, Limit::Read, Limit::Network],
            cause: "cause".into(),
        };
        assert_eq!(
            all.line(),
            "the build ran with no sandbox: the write limit, the read limit, and the network limit are missing (cause). A build script or a proc macro of this change set can change the result"
        );
        assert!(all.line().starts_with(NO_SANDBOX));
        let one = Missing {
            limits: vec![Limit::Network],
            cause: "cause".into(),
        };
        assert_eq!(
            one.line(),
            "the build ran with a partial sandbox: the network limit is missing (cause). A build script or a proc macro of this change set can change the result"
        );
        let two = Missing {
            limits: vec![Limit::Write, Limit::Read],
            cause: "cause".into(),
        };
        assert!(
            two.line()
                .starts_with("the build ran with a partial sandbox: the write limit and the read limit are missing (cause).")
        );
        assert_ne!(all.key(), one.key());
    }
}
