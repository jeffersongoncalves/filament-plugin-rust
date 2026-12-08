//! `verify` and `publish`: everything after the scaffold, driven through
//! git/gh/composer/php/packagist.

use crate::out::Out;
use crate::proc::{Cmd, Run};
use crate::{list, or, php_int, php_json, php_trim, truthy};
use serde_json::{Map, Value, json};
use std::path::Path;

/// Fully non-interactive, same rule as the other commands.
#[derive(clap::Args, Default)]
pub struct VerifyArgs {
    /// plugin repo (default: current directory)
    #[arg(long)]
    pub path: Option<String>,
    /// comma-separated branches to check (default: every N.x branch)
    #[arg(long)]
    pub branches: Option<String>,
    /// unpublished dependency installed from a folder, as vendor/package=PATH (repeatable)
    #[arg(long)]
    pub local: Vec<String>,
    /// run Pint in fix mode instead of --test
    #[arg(long)]
    pub fix: bool,
}

/// Fully non-interactive. Safe to re-run: existing repo, pushed branches and
/// existing releases are left as they are.
#[derive(clap::Args)]
pub struct PublishArgs {
    /// vendor/package, e.g. jeffersongoncalves/filament-settings
    pub vendor_package: String,
    /// plugin repo (default: current directory)
    #[arg(long)]
    pub path: Option<String>,
    /// GitHub description (default: composer.json description of the highest branch)
    #[arg(long)]
    pub description: Option<String>,
    /// comma-separated GitHub topics
    #[arg(long)]
    pub topics: Option<String>,
    /// vendor/package:version that must be on Packagist before releasing (repeatable)
    #[arg(long)]
    pub wait_for: Vec<String>,
    /// seconds to wait for each --wait-for package
    #[arg(long, default_value = "900")]
    pub wait_timeout: String,
    /// release notes body (default: "First release for Filament N.x.")
    #[arg(long)]
    pub notes: Option<String>,
    /// create a private repository
    #[arg(long)]
    pub private: bool,
    /// skip submitting to Packagist
    #[arg(long)]
    pub no_packagist: bool,
    /// print the commands, run nothing
    #[arg(long)]
    pub dry_run: bool,
}

/// `[\w.-]+` (ASCII, like PCRE without /u).
fn word(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

/// `^[\w.-]+/[\w.-]+$`
fn is_package(s: &str) -> bool {
    s.split_once('/').is_some_and(|(v, p)| word(v) && word(p))
}

/// `vendor/package<sep>rest`, split at the first `sep` (the package part can't contain it).
fn package_spec(spec: &str, sep: char) -> Option<(&str, &str)> {
    spec.split_once(sep)
        .filter(|(p, rest)| is_package(p) && !rest.is_empty())
}

fn cwd() -> String {
    std::env::current_dir()
        .map(|d| d.display().to_string())
        .unwrap_or_else(|_| ".".into())
}

/// The `N.x` branches, lowest first; everything else dropped.
pub fn sort_branches<'a>(branches: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut versions: Vec<String> = branches
        .into_iter()
        .map(php_trim)
        .filter(|b| {
            b.strip_suffix(".x")
                .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        })
        .map(String::from)
        .collect();
    versions.sort_by_key(|b| php_int(b));
    versions
}

fn branches_in(run: &mut Run, dir: &str) -> Vec<String> {
    let out = run(&Cmd::new(
        dir,
        &["git", "branch", "--format=%(refname:short)"],
    ))
    .out;
    sort_branches(out.lines())
}

fn composer_at(run: &mut Run, dir: &str, branch: &str) -> Option<Map<String, Value>> {
    let spec = format!("{branch}:composer.json");
    match serde_json::from_str(&run(&Cmd::new(dir, &["git", "show", &spec])).out) {
        Ok(Value::Object(m)) => Some(m),
        _ => None,
    }
}

/// Filament major a branch targets, from its composer.json `filament/filament` constraint.
fn filament_major(run: &mut Run, dir: &str, branch: &str) -> Option<i64> {
    let composer = composer_at(run, dir, branch)?;
    let constraint = composer
        .get("require")?
        .get("filament/filament")?
        .as_str()?;
    let start = constraint.find(|c: char| c.is_ascii_digit())?;
    Some(php_int(&constraint[start..]))
}

/// Lowest version a constraint accepts: `^1.0` -> 1.0.0, `^2.3|^3.0` -> 2.3.0.
pub fn lowest_version(constraint: &str) -> String {
    let Some(start) = constraint.find(|c: char| c.is_ascii_digit()) else {
        return "1.0.0".into();
    };
    let mut parts: Vec<&str> = Vec::new();
    let mut rest = &constraint[start..];
    loop {
        let end = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        parts.push(&rest[..end]);
        rest = &rest[end..];
        match rest.strip_prefix('.') {
            Some(next) if parts.len() < 3 && next.starts_with(|c: char| c.is_ascii_digit()) => {
                rest = next
            }
            _ => break,
        }
    }
    parts.resize(3, "0");
    parts.join(".")
}

/// Whether `package` has `version` on Packagist (with or without a `v` prefix on either side).
/// Any failure (not indexed yet, network) is `false`: the caller keeps polling.
pub fn has_version(base: &str, package: &str, version: &str) -> bool {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(30)))
        .build()
        .into();
    let Ok(body) = agent
        .get(format!("{}/p2/{package}.json", base.trim_end_matches('/')))
        .call()
        .and_then(|mut r| r.body_mut().read_to_string())
    else {
        return false;
    };
    let Ok(data) = serde_json::from_str::<Value>(&body) else {
        return false;
    };
    let wanted = version.trim_start_matches(['v', 'V']);
    data["packages"][package]
        .as_array()
        .is_some_and(|releases| {
            releases.iter().any(|r| {
                r["version"]
                    .as_str()
                    .is_some_and(|v| v.trim_start_matches(['v', 'V']) == wanted)
            })
        })
}

#[derive(Clone, Copy)]
enum Step {
    Pass,
    Fail,
    Skipped,
}

pub fn verify(out: &Out, run: &mut Run, args: &VerifyArgs) -> Result<bool, String> {
    let dir = or(args.path.as_deref(), cwd);
    if !Path::new(&format!("{dir}/.git")).is_dir() {
        out.error(&format!("Not a git repo: {dir}"));
        return Ok(false);
    }

    if !php_trim(&run(&Cmd::new(&dir, &["git", "status", "--porcelain"])).out).is_empty() {
        out.error("The working tree has uncommitted changes — commit or stash them first (verify checks out each branch).");
        return Ok(false);
    }

    let branches = match args.branches.as_deref().filter(|b| truthy(b)) {
        Some(list) => sort_branches(list.split(',')),
        None => branches_in(run, &dir),
    };
    if branches.is_empty() {
        out.error("No N.x branches found.");
        return Ok(false);
    }

    let mut locals = Map::new();
    for spec in &args.local {
        match package_spec(spec, '=').filter(|(_, path)| Path::new(path).is_dir()) {
            Some((package, path)) => {
                locals.insert(package.to_string(), Value::from(path));
            }
            None => {
                out.error(&format!(
                    "--local expects vendor/package=EXISTING_PATH, got: {spec}"
                ));
                return Ok(false);
            }
        }
    }

    let original = php_trim(
        &run(&Cmd::new(
            &dir,
            &["git", "rev-parse", "--abbrev-ref", "HEAD"],
        ))
        .out,
    )
    .to_string();

    let mut rows = Vec::new();
    let mut ok = true;
    for branch in &branches {
        let results = match verify_branch(out, run, &dir, branch, &locals, args.fix) {
            Ok(r) => r,
            Err(e) => {
                if !original.is_empty() {
                    run(&Cmd::new(&dir, &["git", "checkout", "-q", &original]));
                }
                return Err(e);
            }
        };
        ok = ok && !results.iter().any(|r| matches!(r, Step::Fail));
        let mut row = vec![branch.clone()];
        row.extend(results.iter().map(|r| match r {
            Step::Pass => out.paint("32", "ok"),
            Step::Fail => out.paint("31", "FAIL"),
            Step::Skipped => out.paint("90", "skipped"),
        }));
        rows.push(row);
    }
    if !original.is_empty() {
        run(&Cmd::new(&dir, &["git", "checkout", "-q", &original]));
    }

    out.table(&["Branch", "Composer", "Pint", "PHPStan", "Pest"], &rows);
    Ok(ok)
}

/// One check; its output is printed only when it fails.
fn step(run: &mut Run, dir: &str, env: &[(String, String)], cmd: &str) -> Step {
    let r = run(&Cmd::shell(dir, cmd).env(env));
    if r.ok {
        Step::Pass
    } else {
        println!("{}", php_trim(&format!("{}\n{}", r.out, r.err)));
        Step::Fail
    }
}

/// composer, pint, phpstan, pest; `Skipped` when an earlier step failed.
fn verify_branch(
    out: &Out,
    run: &mut Run,
    dir: &str,
    branch: &str,
    locals: &Map<String, Value>,
    fix: bool,
) -> Result<[Step; 4], String> {
    out.info(&format!("Verifying {branch}"));
    let mut results = [Step::Skipped; 4];

    if !run(&Cmd::new(dir, &["git", "checkout", "-q", branch])).ok {
        out.error(&format!("Could not check out {branch}"));
        results[0] = Step::Fail;
        return Ok(results);
    }

    let env = if locals.is_empty() {
        Vec::new()
    } else {
        vec![("COMPOSER".to_string(), write_verify_composer(dir, locals)?)]
    };

    // composer is a .bat shim on Windows, so it goes through the shell (no user input in this line).
    results[0] = step(
        run,
        dir,
        &env,
        "composer update --no-interaction --no-progress --quiet",
    );
    if matches!(results[0], Step::Pass) {
        // Testbench compiles views into vendor/: after switching branches they belong to another Filament.
        let views =
            format!("{dir}/vendor/orchestra/testbench-core/laravel/storage/framework/views");
        for entry in std::fs::read_dir(views).into_iter().flatten().flatten() {
            if entry.path().extension().is_some_and(|e| e == "php") {
                let _ = std::fs::remove_file(entry.path());
            }
        }

        if fix {
            let before = changed_files(run, dir);
            results[1] = step(run, dir, &env, "php vendor/bin/pint");
            let fixed: Vec<String> = changed_files(run, dir)
                .into_iter()
                .filter(|f| !before.contains(f))
                .collect();
            commit_pint_fixes(out, run, dir, branch, &fixed);
        } else {
            results[1] = step(run, dir, &env, "php vendor/bin/pint --test");
        }
        run(&Cmd::shell(dir, "php vendor/bin/phpstan clear-result-cache -q").env(&env));
        results[2] = step(
            run,
            dir,
            &env,
            "php vendor/bin/phpstan analyse --no-progress --memory-limit=1G",
        );
        results[3] = step(run, dir, &env, "php vendor/bin/pest");
    }

    if !env.is_empty() {
        let _ = std::fs::remove_file(format!("{dir}/composer.verify.json"));
        let _ = std::fs::remove_file(format!("{dir}/composer.verify.lock"));
    }
    Ok(results)
}

/// Tracked files with uncommitted changes.
fn changed_files(run: &mut Run, dir: &str) -> Vec<String> {
    php_trim(&run(&Cmd::new(dir, &["git", "diff", "--name-only"])).out)
        .split('\n')
        .filter(|f| truthy(f))
        .map(String::from)
        .collect()
}

/// Pint fix mode rewrites files on this branch: commit them here, otherwise the
/// next checkout would carry them over to the other branches.
fn commit_pint_fixes(out: &Out, run: &mut Run, dir: &str, branch: &str, files: &[String]) {
    if files.is_empty() {
        return;
    }
    let mut add = vec!["git", "add", "--"];
    add.extend(files.iter().map(String::as_str));
    run(&Cmd::new(dir, &add));
    run(&Cmd::new(
        dir,
        &["git", "commit", "-q", "-m", "style: apply Pint"],
    ));
    out.info(&format!(
        "Committed Pint fixes on {branch} ({} files, not pushed)",
        files.len()
    ));
}

/// Copy of the branch's composer.json with path repositories for the --local
/// packages, used through COMPOSER=composer.verify.json so the tracked
/// composer.json is never touched.
fn write_verify_composer(dir: &str, locals: &Map<String, Value>) -> Result<String, String> {
    let path = format!("{dir}/composer.json");
    let raw = std::fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
    let mut composer = match serde_json::from_str(&raw) {
        Ok(Value::Object(m)) => m,
        _ => Map::new(),
    };
    let mut repositories = Vec::new();
    for (package, local) in locals {
        let constraint = composer
            .get("require")
            .and_then(|r| r.get(package))
            .or_else(|| composer.get("require-dev").and_then(|r| r.get(package)))
            .and_then(Value::as_str)
            .unwrap_or("^1.0");
        repositories.push(json!({
            "type": "path",
            "url": local.as_str().unwrap_or_default().replace('\\', "/"),
            "options": {"symlink": false, "versions": {package: lowest_version(constraint)}},
        }));
    }
    composer.insert("repositories".into(), Value::Array(repositories));
    let target = format!("{dir}/composer.verify.json");
    std::fs::write(&target, php_json(&Value::Object(composer)))
        .map_err(|e| format!("{target}: {e}"))?;
    Ok("composer.verify.json".into())
}

pub fn publish(
    out: &Out,
    run: &mut Run,
    has_version: &mut dyn FnMut(&str, &str) -> bool,
    sleep: &mut dyn FnMut(),
    args: &PublishArgs,
) -> Result<bool, String> {
    let package = args.vendor_package.as_str();
    if !is_package(package) {
        out.error(&format!("Expected vendor/package, got: {package}"));
        return Ok(false);
    }
    let dir = or(args.path.as_deref(), cwd);
    let dry_run = args.dry_run;

    if !Path::new(&format!("{dir}/.git")).is_dir() {
        out.error(&format!("Not a git repo: {dir}"));
        return Ok(false);
    }

    let branches = branches_in(run, &dir);
    let Some(highest) = branches.last().cloned() else {
        out.error("No N.x branches found — scaffold them with `create` / `branch` first.");
        return Ok(false);
    };

    let exec = |run: &mut Run, cmd: Cmd| -> bool {
        let printable = cmd.line();
        if dry_run {
            println!("  (dry-run) {printable}");
            return true;
        }
        let r = run(&cmd);
        println!(
            "  {printable} {}",
            if r.ok {
                out.paint("32", "ok")
            } else {
                out.paint("31", "FAILED")
            }
        );
        if !r.ok {
            println!("{}", php_trim(if truthy(&r.err) { &r.err } else { &r.out }));
        }
        r.ok
    };

    // 1. The repo, its settings and release immutability (before the first release).
    if !dry_run && run(&Cmd::new(&dir, &["git", "remote", "get-url", "origin"])).ok {
        out.info("Remote origin already set — skipping repo creation.");
    } else {
        let description = or(args.description.as_deref(), || {
            composer_at(run, &dir, &highest)
                .and_then(|c| c.get("description").map(php_string))
                .unwrap_or_default()
        });
        let visibility = if args.private {
            "--private"
        } else {
            "--public"
        };
        let mut create = vec![
            "gh", "repo", "create", package, visibility, "--source", ".", "--remote", "origin",
        ];
        if !description.is_empty() {
            create.extend(["--description", &description]);
        }
        if !exec(run, Cmd::new(&dir, &create)) {
            return Ok(false);
        }
    }
    // Never --homepage: the Packagist link already lives in the README badges.
    let topics = list(args.topics.as_deref());
    let mut edit = vec![
        "gh",
        "repo",
        "edit",
        package,
        "--enable-wiki=false",
        "--enable-projects=false",
    ];
    for topic in &topics {
        edit.extend(["--add-topic", topic]);
    }
    let immutable = format!("repos/{package}/immutable-releases");
    if !exec(run, Cmd::new(&dir, &edit))
        || !exec(run, Cmd::new(&dir, &["gh", "api", "-X", "PUT", &immutable]))
    {
        return Ok(false);
    }

    // 2. One push per branch: GitHub fires push workflows only for the first ref of a multi-ref push.
    for branch in &branches {
        if !exec(
            run,
            Cmd::new(&dir, &["git", "push", "-u", "origin", branch]),
        ) {
            return Ok(false);
        }
    }

    // 3. Default branch.
    if !exec(
        run,
        Cmd::new(
            &dir,
            &["gh", "repo", "edit", package, "--default-branch", &highest],
        ),
    ) {
        return Ok(false);
    }

    // 4. Dependencies that must be on Packagist before releasing.
    for spec in &args.wait_for {
        let Some((dependency, version)) = package_spec(spec, ':') else {
            out.error(&format!(
                "--wait-for expects vendor/package:version, got: {spec}"
            ));
            return Ok(false);
        };
        if dry_run {
            println!("  (dry-run) wait for {dependency} {version} on Packagist");
            continue;
        }
        let deadline = now() + php_int(&args.wait_timeout);
        while !has_version(dependency, version) {
            if now() >= deadline {
                out.error(&format!("{dependency} {version} is not on Packagist yet — releasing now would fail CI. Re-run publish later."));
                return Ok(false);
            }
            println!("  waiting for {dependency} {version} on Packagist...");
            sleep();
        }
        out.info(&format!("{dependency} {version} is on Packagist."));
    }

    // 5. N.0.0 on every branch, only the highest one --latest.
    for branch in &branches {
        let tag = format!("{}.0.0", php_int(branch));
        if !dry_run
            && run(&Cmd::new(
                &dir,
                &["gh", "release", "view", &tag, "--repo", package],
            ))
            .ok
        {
            out.info(&format!("Release {tag} already exists — skipping."));
            continue;
        }
        let notes = or(args.notes.as_deref(), || {
            match filament_major(run, &dir, branch).filter(|m| *m != 0) {
                Some(m) => format!("First release for Filament {m}.x."),
                None => "First release.".into(),
            }
        });
        let latest = if *branch == highest {
            "--latest"
        } else {
            "--latest=false"
        };
        if !exec(
            run,
            Cmd::new(
                &dir,
                &[
                    "gh", "release", "create", &tag, "--repo", package, "--target", branch,
                    "--title", &tag, latest, "--notes", &notes,
                ],
            ),
        ) {
            return Ok(false);
        }
    }

    // 6. Packagist (a .bat shim on Windows, hence the shell; the package name was validated above).
    if !args.no_packagist
        && !exec(
            run,
            Cmd::shell(&dir, &format!("packagist submit {package}")),
        )
    {
        return Ok(false);
    }

    out.info(&format!(
        "{}{package} published: {} ({highest} is latest).",
        if dry_run { "[dry-run] " } else { "" },
        branches.join(", ")
    ));
    // GitHub's API can't set the social preview image; it has to be uploaded in Settings > Social preview.
    out.warn(&format!(
        "Upload the banner as the social preview: https://github.com/{package}/settings"
    ));
    Ok(true)
}

/// `(string)` of a decoded JSON scalar.
fn php_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Bool(true) => "1".into(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proc::Res;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    /// Like the PHP tests' fakeRepo(): a `.git` folder and a composer.json.
    fn fake_repo() -> String {
        let dir = std::env::temp_dir().join(format!(
            "filament-plugin-unit-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        std::fs::write(
            dir.join("composer.json"),
            r#"{"require":{"acme/laravel-thing":"^1.0"}}"#,
        )
        .unwrap();
        dir.display().to_string()
    }

    fn res(ok: bool, out: &str) -> Res {
        Res {
            ok,
            out: out.into(),
            err: String::new(),
        }
    }

    type Answer = Box<dyn FnMut() -> Res>;

    /// Process fake answering the read-only git/gh calls; `overrides` win (first match).
    struct Fake {
        ran: Vec<(String, Vec<(String, String)>)>,
        overrides: Vec<(&'static str, Answer)>,
    }

    impl Fake {
        fn new() -> Self {
            Self {
                ran: Vec::new(),
                overrides: Vec::new(),
            }
        }

        fn with(mut self, needle: &'static str, f: impl FnMut() -> Res + 'static) -> Self {
            self.overrides.push((needle, Box::new(f)));
            self
        }

        fn call(&mut self, c: &Cmd) -> Res {
            let line = c.line();
            self.ran.push((line.clone(), c.env.clone()));
            for (needle, f) in &mut self.overrides {
                if line.contains(*needle) {
                    return f();
                }
            }
            let show = r#"{"description":"A plugin","require":{"filament/filament":"^5.3"}}"#;
            match () {
                _ if line.starts_with("git status") => res(true, ""),
                _ if line.starts_with("git branch") => res(true, "main\n2.x\n1.x\n3.x\n"),
                _ if line.starts_with("git rev-parse") => res(true, "3.x\n"),
                _ if line.starts_with("git show") => res(true, show),
                _ if line.starts_with("git remote get-url") => res(false, ""),
                _ if line.starts_with("gh release view") => res(false, ""),
                _ => res(true, ""),
            }
        }

        fn ran(&self, needle: &str) -> bool {
            self.ran.iter().any(|(l, _)| l.contains(needle))
        }

        fn times(&self, needle: &str) -> usize {
            self.ran.iter().filter(|(l, _)| l.contains(needle)).count()
        }
    }

    fn out() -> Out {
        Out {
            color: false,
            width: 80,
        }
    }

    fn verify_with(fake: &mut Fake, args: VerifyArgs) -> bool {
        verify(&out(), &mut |c: &Cmd| fake.call(c), &args).unwrap()
    }

    fn publish_args(dir: &str) -> PublishArgs {
        PublishArgs {
            vendor_package: "acme/filament-thing".into(),
            path: Some(dir.into()),
            description: None,
            topics: None,
            wait_for: Vec::new(),
            wait_timeout: "900".into(),
            notes: None,
            private: false,
            no_packagist: false,
            dry_run: false,
        }
    }

    fn publish_with(
        fake: &mut Fake,
        has: &mut dyn FnMut(&str, &str) -> bool,
        sleeps: &mut usize,
        args: &PublishArgs,
    ) -> bool {
        publish(
            &out(),
            &mut |c: &Cmd| fake.call(c),
            has,
            &mut || *sleeps += 1,
            args,
        )
        .unwrap()
    }

    #[test]
    fn sorts_version_branches_numerically_and_ignores_the_rest() {
        assert_eq!(
            sort_branches(["main", "10.x", "2.x", " 1.x ", "feature/x"]),
            ["1.x", "2.x", "10.x"]
        );
        assert_eq!(lowest_version("^2.3|^3.0"), "2.3.0");
        assert_eq!(lowest_version("^1"), "1.0.0");
        assert_eq!(lowest_version("~1.2.3.4"), "1.2.3");
        assert_eq!(lowest_version("*"), "1.0.0");
    }

    #[test]
    fn verifies_every_branch_and_goes_back_to_the_original_one() {
        let mut fake = Fake::new();
        let dir = fake_repo();
        assert!(verify_with(
            &mut fake,
            VerifyArgs {
                path: Some(dir.clone()),
                ..Default::default()
            }
        ));
        assert!(fake.ran("git checkout -q 1.x"));
        assert!(fake.ran("git checkout -q 2.x"));
        assert!(fake.ran("vendor/bin/pint --test"));
        assert!(fake.ran("phpstan clear-result-cache"));
        assert!(fake.ran("vendor/bin/pest"));
        assert_eq!(
            fake.ran.last().unwrap().0,
            "git checkout -q 3.x",
            "back on the original branch"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn fails_when_a_check_fails_on_a_branch() {
        let mut fake = Fake::new().with("phpstan analyse", || res(false, "boom"));
        let dir = fake_repo();
        assert!(!verify_with(
            &mut fake,
            VerifyArgs {
                path: Some(dir.clone()),
                branches: Some("2.x".into()),
                ..Default::default()
            }
        ));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn commits_pint_fixes_on_their_own_branch() {
        let mut diffs = vec!["", "src/Plugin.php\n", "", ""].into_iter();
        let mut fake = Fake::new().with("git diff --name-only", move || {
            res(true, diffs.next().unwrap_or(""))
        });
        let dir = fake_repo();
        assert!(verify_with(
            &mut fake,
            VerifyArgs {
                path: Some(dir.clone()),
                branches: Some("1.x,2.x".into()),
                fix: true,
                ..Default::default()
            }
        ));
        assert!(fake.ran("vendor/bin/pint"));
        assert!(!fake.ran("pint --test"));
        assert!(fake.ran("git add -- src/Plugin.php"));
        assert_eq!(fake.times("git commit -q -m style: apply Pint"), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn refuses_to_run_on_a_dirty_working_tree() {
        let mut fake = Fake::new().with("git status", || res(true, " M src/Plugin.php\n"));
        let dir = fake_repo();
        assert!(!verify_with(
            &mut fake,
            VerifyArgs {
                path: Some(dir.clone()),
                ..Default::default()
            }
        ));
        assert!(!fake.ran("git checkout"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn installs_local_packages_through_a_throwaway_composer_file() {
        let local = std::env::temp_dir().display().to_string();
        let dir = fake_repo();
        let verify_file = format!("{dir}/composer.verify.json");
        let seen = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
        let seen2 = seen.clone();
        let vf = verify_file.clone();
        let mut fake = Fake::new().with("composer update", move || {
            *seen2.borrow_mut() = std::fs::read_to_string(&vf).unwrap_or_default();
            res(true, "")
        });
        assert!(verify_with(
            &mut fake,
            VerifyArgs {
                path: Some(dir.clone()),
                branches: Some("1.x".into()),
                local: vec![format!("acme/laravel-thing={local}")],
                ..Default::default()
            }
        ));
        assert!(
            fake.ran
                .iter()
                .any(|(l, env)| l.starts_with("composer update")
                    && env.contains(&("COMPOSER".into(), "composer.verify.json".into())))
        );
        let written: Value = serde_json::from_str(&seen.borrow()).unwrap();
        assert_eq!(written["repositories"][0]["type"], "path");
        assert_eq!(
            written["repositories"][0]["options"]["versions"]["acme/laravel-thing"],
            "1.0.0"
        );
        assert!(!Path::new(&verify_file).exists());
        assert!(
            !std::fs::read_to_string(format!("{dir}/composer.json"))
                .unwrap()
                .contains("repositories")
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn rejects_a_malformed_local() {
        let mut fake = Fake::new();
        let dir = fake_repo();
        assert!(!verify_with(
            &mut fake,
            VerifyArgs {
                path: Some(dir.clone()),
                local: vec!["acme/thing=/does/not/exist".into()],
                ..Default::default()
            }
        ));
        assert!(!fake.ran("git checkout"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn publishes_repo_branches_default_branch_releases_and_packagist() {
        let mut fake = Fake::new();
        let dir = fake_repo();
        let mut args = publish_args(&dir);
        args.topics = Some("filament,laravel".into());
        assert!(publish_with(&mut fake, &mut |_, _| true, &mut 0, &args));
        assert!(fake.ran("gh repo create acme/filament-thing --public --source . --remote origin --description A plugin"));
        assert!(fake.ran("--add-topic filament --add-topic laravel"));
        assert!(!fake.ran("--homepage"));
        assert!(fake.ran("gh api -X PUT repos/acme/filament-thing/immutable-releases"));
        assert!(fake.ran("git push -u origin 1.x"));
        assert!(fake.ran("git push -u origin 3.x"));
        assert!(fake.ran("--default-branch 3.x"));
        assert!(fake.ran("gh release create 1.0.0 --repo acme/filament-thing --target 1.x --title 1.0.0 --latest=false"));
        assert!(fake.ran("gh release create 3.0.0 --repo acme/filament-thing --target 3.x --title 3.0.0 --latest --notes First release for Filament 5.x."));
        assert!(fake.ran("packagist submit acme/filament-thing"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn skips_what_already_exists_when_re_run() {
        let mut fake = Fake::new()
            .with("git remote get-url", || {
                res(true, "git@github.com:acme/filament-thing.git")
            })
            .with("gh release view", || res(true, "{}"));
        let dir = fake_repo();
        let mut args = publish_args(&dir);
        args.no_packagist = true;
        assert!(publish_with(&mut fake, &mut |_, _| true, &mut 0, &args));
        assert!(!fake.ran("gh repo create"));
        assert!(!fake.ran("gh release create"));
        assert!(!fake.ran("packagist submit"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn waits_for_a_dependency_on_packagist_before_releasing() {
        let mut fake = Fake::new();
        let dir = fake_repo();
        let mut args = publish_args(&dir);
        args.wait_for = vec!["acme/laravel-thing:1.0.0".into()];
        let mut answers = [false, false, true].into_iter();
        let mut sleeps = 0;
        assert!(publish_with(
            &mut fake,
            &mut |p, v| {
                assert_eq!((p, v), ("acme/laravel-thing", "1.0.0"));
                answers.next().unwrap()
            },
            &mut sleeps,
            &args
        ));
        assert_eq!(sleeps, 2);
        assert!(fake.ran("gh release create 3.0.0"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn stops_before_releasing_when_the_dependency_never_shows_up() {
        let mut fake = Fake::new();
        let dir = fake_repo();
        let mut args = publish_args(&dir);
        args.wait_for = vec!["acme/laravel-thing:1.0.0".into()];
        args.wait_timeout = "0".into();
        assert!(!publish_with(&mut fake, &mut |_, _| false, &mut 0, &args));
        assert!(!fake.ran("gh release create"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn dry_run_runs_nothing() {
        let mut fake = Fake::new();
        let dir = fake_repo();
        let mut args = publish_args(&dir);
        args.dry_run = true;
        assert!(publish_with(&mut fake, &mut |_, _| true, &mut 0, &args));
        assert!(!fake.ran("gh repo create"));
        assert!(!fake.ran("git push"));
        assert!(!fake.ran("packagist"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn has_version_ignores_the_v_prefix_and_treats_errors_as_missing() {
        let mut server = mockito::Server::new();
        let body = |versions: &[&str]| {
            json!({"packages": {"acme/thing": versions.iter().map(|v| json!({"version": v})).collect::<Vec<_>>()}})
                .to_string()
        };
        let m = server
            .mock("GET", "/p2/acme/thing.json")
            .with_body(body(&["v1.2.0", "3.0.0"]))
            .expect(4)
            .create();
        let base = server.url();
        assert!(has_version(&base, "acme/thing", "1.2.0"));
        assert!(has_version(&base, "acme/thing", "v1.2.0"));
        assert!(has_version(&base, "acme/thing", "v3.0.0"));
        assert!(!has_version(&base, "acme/thing", "1.1.1"));
        m.assert();

        server
            .mock("GET", "/p2/acme/missing.json")
            .with_status(404)
            .create();
        assert!(!has_version(&base, "acme/missing", "1.0.0"));
    }
}
