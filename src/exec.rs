//! Running the stages: every stage but the last as a child, the last one exec'd
//! (Unix) or spawned and waited for (Windows) (spec 3.4).

use crate::plan::{Run, Stage};
use std::process::{Command, ExitStatus};

fn command(stage: &Stage) -> Command {
    let mut cmd = match &stage.run {
        Run::Shell { line, shell } => shell_command(stage, line, shell.as_deref()),
        Run::Bin { path, name, args } => bin_command(path, name, args),
    };
    cmd.current_dir(&stage.dir)
        .env_clear()
        .envs(stage.env.iter());
    cmd
}

/// D10.4: the binary itself, no shell, the arguments as they are (argv[0]: its name, as
/// a PATH lookup gives it).
#[cfg(unix)]
fn bin_command(path: &std::path::Path, name: &str, args: &[String]) -> Command {
    use std::os::unix::process::CommandExt;
    let mut cmd = Command::new(path);
    cmd.arg0(name).args(args);
    cmd
}

/// Windows: the `.cmd` shim (or `.exe`) through `%ComSpec% /d /s /c`, its path quoted
/// and the arguments quoted as for a script, the whole wrapped in quotes that `/s`
/// removes.
#[cfg(windows)]
fn bin_command(path: &std::path::Path, _name: &str, args: &[String]) -> Command {
    use std::os::windows::process::CommandExt;
    let line = crate::quote::append_args(&format!("\"{}\"", path.display()), args);
    let comspec = std::env::var_os("ComSpec").unwrap_or_else(|| "cmd".into());
    let mut cmd = Command::new(comspec);
    cmd.raw_arg("/d /s /c").raw_arg(format!("\"{line}\""));
    cmd
}

/// The basename of a shell path, lower-cased, without `.exe`.
fn shell_basename(shell: &str) -> String {
    let base = shell
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(shell)
        .to_ascii_lowercase();
    base.strip_suffix(".exe")
        .map(str::to_string)
        .unwrap_or(base)
}

/// pnpm's `BOURNE_SHELLS`: the shells the explicit `exec` of `src/shell.rs` is written
/// for (D12: any other `script-shell` gets the line as it is).
#[cfg(unix)]
fn is_bourne(shell: &str) -> bool {
    matches!(
        shell_basename(shell).as_str(),
        "sh" | "dash" | "bash" | "ash" | "zsh" | "ksh" | "mksh"
    )
}

fn shell_command(stage: &Stage, line: &str, script_shell: Option<&str>) -> Command {
    let mut cmd;
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        match script_shell {
            None => {
                // `sh` from the stage's PATH, as Node's spawn finds it for pnpm
                let sh =
                    crate::env::which("sh", stage.env.path()).unwrap_or_else(|| "/bin/sh".into());
                cmd = Command::new(sh);
                cmd.arg0("sh");
                cmd.arg("-c").arg(crate::shell::exec_last_command(line));
            }
            Some(shell) => {
                // as Node's spawn: a name through the stage's PATH, a path relative to
                // the package directory
                let program = if shell.contains('/') {
                    stage.dir.join(shell)
                } else {
                    crate::env::which(shell, stage.env.path()).unwrap_or_else(|| shell.into())
                };
                cmd = Command::new(program);
                cmd.arg0(shell);
                let line = if is_bourne(shell) {
                    crate::shell::exec_last_command(line)
                } else {
                    line.to_string()
                };
                cmd.arg("-c").arg(line);
            }
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        match script_shell {
            // pnpm's selectShell: cmd keeps `/d /s /c` and verbatim arguments
            None => {
                let comspec = stage
                    .env
                    .get("ComSpec")
                    .map(|s| s.to_os_string())
                    .unwrap_or_else(|| "cmd".into());
                cmd = Command::new(comspec);
                cmd.raw_arg("/d /s /c").raw_arg(line);
            }
            Some(shell) if matches!(shell_basename(shell).as_str(), "cmd") => {
                cmd = Command::new(shell);
                cmd.raw_arg("/d /s /c").raw_arg(line);
            }
            Some(shell) => {
                cmd = Command::new(shell);
                cmd.arg("-c").arg(line);
            }
        }
    }
    cmd
}

/// Runs the stages; returns only on a failure to start one (the error message), or
/// on Windows with the last stage's status.
pub fn run(stages: Vec<Stage>) -> Result<i32, String> {
    let Some((last, before)) = stages.split_last() else {
        return Ok(0);
    };
    for stage in before {
        let status = spawn_and_wait(stage)?;
        if !status.success() {
            finish(status);
        }
    }
    exec_last(last)
}

fn spawn_and_wait(stage: &Stage) -> Result<ExitStatus, String> {
    relay::arm();
    let mut child = match command(stage).spawn() {
        Ok(c) => c,
        Err(e) => {
            relay::disarm();
            return Err(format!("cannot start \"{}\": {e}", stage.describe()));
        }
    };
    relay::child(child.id());
    let status = child.wait().map_err(|e| e.to_string());
    relay::disarm();
    status
}

#[cfg(unix)]
fn exec_last(stage: &Stage) -> Result<i32, String> {
    use std::os::unix::process::CommandExt;
    let err = command(stage).exec();
    Err(format!("cannot execute \"{}\": {err}", stage.describe()))
}

#[cfg(windows)]
fn exec_last(stage: &Stage) -> Result<i32, String> {
    let status = spawn_and_wait(stage)?;
    finish(status)
}

/// Ends ghostrun the way the stage ended: the same exit status, or on Unix the same
/// signal.
fn finish(status: ExitStatus) -> ! {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = status.signal() {
            unsafe {
                libc::signal(sig, libc::SIG_DFL);
                let mut set: libc::sigset_t = std::mem::zeroed();
                libc::sigemptyset(&mut set);
                libc::sigaddset(&mut set, sig);
                libc::sigprocmask(libc::SIG_UNBLOCK, &set, std::ptr::null_mut());
                libc::kill(libc::getpid(), sig);
            }
            std::process::exit(128 + sig);
        }
    }
    std::process::exit(status.code().unwrap_or(1))
}

#[cfg(unix)]
mod relay {
    //! While a child stage runs, SIGINT, SIGTERM, SIGHUP and SIGQUIT sent to ghostrun
    //! are passed on to it (as pnpm does), and ghostrun goes on waiting. A signal
    //! ghostrun was started with ignored (`nohup`, a background job) stays ignored,
    //! for the child and for the stage exec'd after it.
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicI32, Ordering};

    static CHILD: AtomicI32 = AtomicI32::new(0);
    /// a signal that came while no child pid was set
    static PENDING: AtomicI32 = AtomicI32::new(0);
    const SIGNALS: [libc::c_int; 4] = [libc::SIGINT, libc::SIGTERM, libc::SIGHUP, libc::SIGQUIT];
    /// the dispositions replaced by `arm`, restored by `disarm`
    static SAVED: Mutex<Vec<(libc::c_int, libc::sigaction)>> = Mutex::new(Vec::new());

    extern "C" fn handler(sig: libc::c_int) {
        let pid = CHILD.load(Ordering::SeqCst);
        if pid > 0 {
            unsafe {
                libc::kill(pid, sig);
            }
        } else {
            PENDING.store(sig, Ordering::SeqCst);
        }
    }

    /// Before spawning: catch the signals that are not ignored.
    pub fn arm() {
        CHILD.store(0, Ordering::SeqCst);
        PENDING.store(0, Ordering::SeqCst);
        let mut saved = SAVED.lock().unwrap_or_else(|e| e.into_inner());
        saved.clear();
        for sig in SIGNALS {
            unsafe {
                let mut old: libc::sigaction = std::mem::zeroed();
                libc::sigaction(sig, std::ptr::null(), &mut old);
                if old.sa_sigaction == libc::SIG_IGN {
                    continue;
                }
                let mut sa: libc::sigaction = std::mem::zeroed();
                sa.sa_sigaction = handler as *const () as usize;
                sa.sa_flags = libc::SA_RESTART;
                libc::sigemptyset(&mut sa.sa_mask);
                libc::sigaction(sig, &sa, std::ptr::null_mut());
                saved.push((sig, old));
            }
        }
    }

    /// After spawning: relay to this pid, including a signal caught meanwhile.
    pub fn child(pid: u32) {
        CHILD.store(pid as i32, Ordering::SeqCst);
        let sig = PENDING.swap(0, Ordering::SeqCst);
        if sig > 0 {
            unsafe {
                libc::kill(pid as i32, sig);
            }
        }
    }

    /// After the child ended: the previous dispositions back; a signal that came
    /// after the child ended is now delivered to ghostrun itself.
    pub fn disarm() {
        CHILD.store(0, Ordering::SeqCst);
        let mut saved = SAVED.lock().unwrap_or_else(|e| e.into_inner());
        for (sig, old) in saved.drain(..) {
            unsafe {
                libc::sigaction(sig, &old, std::ptr::null_mut());
            }
        }
        let sig = PENDING.swap(0, Ordering::SeqCst);
        if sig > 0 {
            unsafe {
                libc::raise(sig);
            }
        }
    }
}

#[cfg(windows)]
mod relay {
    //! The console sends Ctrl+C to every process attached to it, the command
    //! included: ghostrun only ignores it and waits for the command's status. A
    //! handler that returns TRUE, not the NULL-handler form, whose "ignore Ctrl+C"
    //! flag child processes would inherit.
    use windows_sys::Win32::Foundation::BOOL;
    use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;

    unsafe extern "system" fn ignore(_ctrl_type: u32) -> BOOL {
        1
    }

    pub fn arm() {
        unsafe {
            SetConsoleCtrlHandler(Some(ignore), 1);
        }
    }

    pub fn child(_pid: u32) {}

    pub fn disarm() {
        unsafe {
            SetConsoleCtrlHandler(Some(ignore), 0);
        }
    }
}
