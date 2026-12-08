//! External commands (git, gh, composer, php, packagist) behind one function
//! type, so the commands can be tested against a fake like the PHP version's
//! `Process::fake()`.

use std::process::{Command, Stdio};

pub struct Cmd {
    pub dir: String,
    pub args: Vec<String>,
    /// Run `args[0]` through the shell: composer/php/packagist are `.bat`
    /// shims on Windows, which `Command` can't spawn directly.
    pub shell: bool,
    pub env: Vec<(String, String)>,
}

impl Cmd {
    pub fn new(dir: &str, args: &[&str]) -> Self {
        Self {
            dir: dir.to_string(),
            args: args.iter().map(|a| a.to_string()).collect(),
            shell: false,
            env: Vec::new(),
        }
    }

    pub fn shell(dir: &str, line: &str) -> Self {
        Self {
            shell: true,
            ..Self::new(dir, &[line])
        }
    }

    pub fn env(mut self, env: &[(String, String)]) -> Self {
        self.env = env.to_vec();
        self
    }

    /// The command as printed and as matched by test fakes.
    pub fn line(&self) -> String {
        self.args.join(" ")
    }
}

#[derive(Default)]
pub struct Res {
    pub ok: bool,
    pub out: String,
    pub err: String,
}

pub type Run<'a> = dyn FnMut(&Cmd) -> Res + 'a;

pub fn run_real(c: &Cmd) -> Res {
    let mut p = if c.shell {
        shell(&c.args[0])
    } else {
        let mut p = Command::new(&c.args[0]);
        p.args(&c.args[1..]);
        p
    };
    if !c.dir.is_empty() {
        p.current_dir(&c.dir);
    }
    p.envs(c.env.iter().map(|(k, v)| (k, v)));
    p.stdin(Stdio::null());
    match p.output() {
        Ok(o) => Res {
            ok: o.status.success(),
            out: String::from_utf8_lossy(&o.stdout).into_owned(),
            err: String::from_utf8_lossy(&o.stderr).into_owned(),
        },
        Err(e) => Res {
            ok: false,
            out: String::new(),
            err: format!("{}: {e}", c.args[0]),
        },
    }
}

#[cfg(windows)]
fn shell(line: &str) -> Command {
    use std::os::windows::process::CommandExt;
    let mut p = Command::new("cmd");
    p.arg("/D").arg("/C").raw_arg(line);
    p
}

#[cfg(not(windows))]
fn shell(line: &str) -> Command {
    let mut p = Command::new("sh");
    p.arg("-c").arg(line);
    p
}
