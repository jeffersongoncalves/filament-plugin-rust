mod out;
mod proc;
mod ship;

use clap::{CommandFactory, Parser, Subcommand};
use out::Out;
use proc::{Cmd, Run};
use serde_json::{Map, Value, json};
use std::path::Path;
use std::process::ExitCode;

const REPO_OWNER: &str = "jeffersongoncalves";
const REPO_NAME: &str = "filament-plugin-rust";

const MIN_FILAMENT: i64 = 3;
const MAX_FILAMENT: i64 = 5;

/// Scaffold new open-source Filament plugins with multi-branch git already configured.
#[derive(Parser)]
#[command(name = "filament-plugin", version)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Scaffold a new open-source Filament plugin with multi-branch git already configured (branch-to-Filament-major mapping controlled by --filament-version/--to-filament-version).
    Create(CreateArgs),
    /// Add a new Filament-version branch to an existing plugin repo.
    Branch(BranchArgs),
    /// Run Pint, PHPStan (cleared cache) and Pest on every version branch of a plugin.
    Verify(ship::VerifyArgs),
    /// Create the GitHub repo, push every N.x branch, cut the first releases (only the highest one --latest) and submit to Packagist.
    Publish(ship::PublishArgs),
    /// Update the filament-plugin CLI to the latest version
    SelfUpdate {
        /// Only check for updates without installing
        #[arg(long)]
        check: bool,
    },
}

/// Fully non-interactive: every input comes from arguments/options so an AI
/// agent (or any script) can call this without a TTY. Never prompt here.
#[derive(clap::Args)]
struct CreateArgs {
    /// vendor/package, e.g. jeffersongoncalves/filament-settings
    vendor_package: String,
    /// short description of the plugin
    description: Option<String>,
    /// branch name for the single-branch case (ignored when --all-branches is set)
    #[arg(long, default_value = "1.x")]
    branch: String,
    /// Filament major (3, 4 or 5) for the starting/single branch
    #[arg(long, default_value = "3")]
    filament_version: String,
    /// Filament major to end at when --all-branches is set (default: 5)
    #[arg(long)]
    to_filament_version: Option<String>,
    /// scaffold sequential branches spanning --filament-version..--to-filament-version (2.x built off 1.x, 3.x off 2.x, ...)
    #[arg(long)]
    all_branches: bool,
    /// target directory (default: ./<package> under cwd)
    #[arg(long)]
    path: Option<String>,
    /// PSR-4 root namespace, e.g. "JeffersonGoncalves\Filament\Ban" (default: Vendor\Filament\Name)
    #[arg(long)]
    namespace: Option<String>,
    /// comma-separated composer keywords (default: laravel,filament,filament-plugin,<package>)
    #[arg(long)]
    keywords: Option<String>,
    /// extra runtime deps, comma-separated name:constraint
    #[arg(long)]
    require: Option<String>,
    /// defaults to `git config user.name`
    #[arg(long)]
    author: Option<String>,
    /// defaults to `git config user.email`
    #[arg(long)]
    email: Option<String>,
    /// skip git init/commit
    #[arg(long)]
    no_git: bool,
    /// print planned actions, write nothing
    #[arg(long)]
    dry_run: bool,
}

/// Fully non-interactive, same rule as `create`.
#[derive(clap::Args)]
struct BranchArgs {
    /// vendor/package, e.g. jeffersongoncalves/filament-settings
    vendor_package: String,
    /// name of the branch to create (any name, e.g. 2.x), required
    #[arg(long)]
    branch: Option<String>,
    /// Filament major (3, 4 or 5) this branch targets, required
    #[arg(long)]
    filament_version: Option<String>,
    /// existing plugin repo, required
    #[arg(long)]
    path: Option<String>,
    /// branch to branch off (default: current HEAD)
    #[arg(long)]
    from: Option<String>,
    /// print planned actions, write nothing
    #[arg(long)]
    dry_run: bool,
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(e) => {
            let _ = e.print();
            // Like Symfony Console: usage errors exit 1, help/version exit 0.
            return ExitCode::from(u8::from(e.use_stderr()));
        }
    };
    let out = Out::new();
    let run = &mut proc::run_real;
    let result = match cli.command {
        None => {
            let _ = Cli::command().print_help();
            Ok(true)
        }
        Some(Command::Create(args)) => create(&out, run, &args),
        Some(Command::Branch(args)) => branch(&out, run, &args),
        Some(Command::Verify(args)) => ship::verify(&out, run, &args),
        Some(Command::Publish(args)) => {
            let base = std::env::var("PACKAGIST_REPO_URL")
                .unwrap_or_else(|_| "https://repo.packagist.org".into());
            ship::publish(
                &out,
                run,
                &mut |p, v| ship::has_version(&base, p, v),
                &mut || std::thread::sleep(std::time::Duration::from_secs(20)),
                &args,
            )
        }
        Some(Command::SelfUpdate { check }) => Ok(self_update(&out, check)),
    };
    let ok = result.unwrap_or_else(|e| {
        out.error(&e);
        false
    });
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// PHP truthiness of a string: "" and "0" are false.
pub fn truthy(s: &str) -> bool {
    !s.is_empty() && s != "0"
}

/// `$a ?: $b` for optional string options.
pub fn or(value: Option<&str>, fallback: impl FnOnce() -> String) -> String {
    match value {
        Some(v) if truthy(v) => v.to_string(),
        _ => fallback(),
    }
}

/// PHP's `trim()`: only " \t\n\r\0\x0B".
pub fn php_trim(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\n', '\r', '\0', '\x0B'])
}

/// PHP's `(int)` cast of a string: leading whitespace, optional sign, digits; anything else is 0.
pub fn php_int(s: &str) -> i64 {
    let s = s.trim_start_matches([' ', '\t', '\n', '\r', '\x0B', '\x0C']);
    let (sign, digits) = match s.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, s.strip_prefix('+').unwrap_or(s)),
    };
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    digits[..end].parse::<i64>().map_or(0, |n| sign * n)
}

/// `explode(',', $s)` trimmed, falsy entries dropped (array_filter).
pub fn list(s: Option<&str>) -> Vec<String> {
    s.unwrap_or("")
        .split(',')
        .map(php_trim)
        .filter(|s| truthy(s))
        .map(String::from)
        .collect()
}

/// `Scaffold::studly()`: ucwords over `-`/`_`/space-separated words, separators removed.
fn studly(value: &str) -> String {
    let spaced = value.replace(['-', '_'], " ");
    let mut upper = true;
    let mut out = String::with_capacity(spaced.len());
    for c in spaced.chars() {
        out.push(if upper { c.to_ascii_uppercase() } else { c });
        upper = matches!(c, ' ' | '\t' | '\r' | '\n' | '\x0C' | '\x0B');
    }
    out.replace(['-', '_', ' '], "")
}

/// HOME, then USERPROFILE, then HOMEDRIVE+HOMEPATH: the first that is a
/// directory wins, else the first that is set, else the working directory.
fn home_dir() -> String {
    let var = |k: &str| std::env::var(k).unwrap_or_default();
    let (drive, path) = (var("HOMEDRIVE"), var("HOMEPATH"));
    let candidates = [
        var("HOME"),
        var("USERPROFILE"),
        if drive.is_empty() || path.is_empty() {
            String::new()
        } else {
            drive + &path
        },
    ];
    let pick = candidates
        .iter()
        .find(|c| !c.is_empty() && Path::new(c).is_dir())
        .or_else(|| candidates.iter().find(|c| !c.is_empty()))
        .cloned()
        .unwrap_or_else(|| {
            std::env::current_dir()
                .map(|d| d.to_string_lossy().into_owned())
                .unwrap_or_else(|_| ".".into())
        });
    pick.trim_end_matches(['/', '\\']).to_string()
}

/// `~/.package/vendornamespace.json` (or PACKAGE_NAMESPACES_FILE), shared with
/// laravel-package: a flat `slug => Casing` object. Missing or malformed
/// files are an empty map.
fn namespaces() -> Map<String, Value> {
    let file = std::env::var("PACKAGE_NAMESPACES_FILE")
        .ok()
        .filter(|f| !f.is_empty())
        .unwrap_or_else(|| {
            let sep = std::path::MAIN_SEPARATOR;
            format!("{}{sep}.package{sep}vendornamespace.json", home_dir())
        });
    let Ok(Value::Object(decoded)) = std::fs::read_to_string(file)
        .map_err(|_| ())
        .and_then(|raw| serde_json::from_str(&raw).map_err(|_| ()))
    else {
        return Map::new();
    };
    decoded
        .into_iter()
        // PHP turns integer-like keys into ints, which the original skips.
        .filter(|(slug, casing)| {
            !slug.is_empty()
                && slug.parse::<i64>().map_or(true, |n| n.to_string() != *slug)
                && casing.as_str().is_some_and(|c| !c.is_empty())
        })
        .map(|(slug, casing)| (slug.to_ascii_lowercase(), casing))
        .collect()
}

fn segment(map: &Map<String, Value>, slug: &str) -> String {
    map.get(&slug.to_ascii_lowercase())
        .and_then(Value::as_str)
        .map_or_else(|| studly(slug), String::from)
}

/// filament-ban => Vendor\Filament\Ban: the `filament-` prefix moves into its
/// own segment so the classes don't repeat it.
fn root_namespace(map: &Map<String, Value>, vendor: &str, package: &str) -> String {
    let name = segment(map, package.strip_prefix("filament-").unwrap_or(package));
    let name = if truthy(&name) { name } else { "Plugin".into() };
    format!("{}\\Filament\\{name}", segment(map, vendor))
}

/// `Str::afterLast($namespace, '\\')`.
fn last_segment(namespace: &str) -> &str {
    namespace.rsplit('\\').next().unwrap_or(namespace)
}

/// Replace `{KEY}` placeholders in one pass, so values are never re-expanded.
fn render(template: &str, vars: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        match vars
            .iter()
            .find(|(k, _)| rest[1..].starts_with(k) && rest[1 + k.len()..].starts_with('}'))
        {
            Some((k, v)) => {
                out.push_str(v);
                rest = &rest[k.len() + 2..];
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// `json_encode(..., JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE)`.
pub fn php_json(value: &Value) -> String {
    let mut buf = Vec::new();
    let fmt = serde_json::ser::PrettyFormatter::with_indent(b"    ");
    let mut ser = serde_json::Serializer::with_formatter(&mut buf, fmt);
    serde::Serialize::serialize(value, &mut ser).expect("serializing a Value cannot fail");
    // PHP still escapes the two line terminators without JSON_UNESCAPED_LINE_TERMINATORS.
    String::from_utf8(buf)
        .expect("serde_json writes UTF-8")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

/// `json_decode($raw, true)` then re-encoded: an empty object comes back as `[]`.
fn php_decode(value: Value) -> Value {
    match value {
        Value::Object(m) if m.is_empty() => Value::Array(Vec::new()),
        Value::Object(m) => Value::Object(m.into_iter().map(|(k, v)| (k, php_decode(v))).collect()),
        Value::Array(a) => Value::Array(a.into_iter().map(php_decode).collect()),
        v => v,
    }
}

/// A decoded PHP array as a map (lists get their index keys).
fn php_array(value: Value) -> Option<Map<String, Value>> {
    match value {
        Value::Object(m) => Some(m),
        Value::Array(a) => Some(
            a.into_iter()
                .enumerate()
                .map(|(i, v)| (i.to_string(), v))
                .collect(),
        ),
        _ => None,
    }
}

/// `array_replace_recursive($base, $patch)`: existing keys keep their position, new ones append.
fn replace_recursive(
    mut base: Map<String, Value>,
    patch: Map<String, Value>,
) -> Map<String, Value> {
    for (k, v) in patch {
        let merged = match (base.get(&k).cloned().and_then(php_array), v) {
            (Some(old), Value::Object(new)) => Value::Object(replace_recursive(old, new)),
            (_, v) => v,
        };
        base.insert(k, merged);
    }
    base
}

/// Current year in UTC (PHP's `date('Y')` with the default timezone).
fn year() -> i64 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    // Howard Hinnant's civil_from_days.
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    yoe + era * 400 + i64::from(mp >= 10)
}

fn git_config(run: &mut Run, key: &str) -> String {
    php_trim(&run(&Cmd::new("", &["git", "config", "--get", key])).out).to_string()
}

/// php floor, orchestra/testbench range and the CI Laravel version, per Filament major.
fn filament_versions(major: i64) -> (&'static str, &'static str, &'static str, &'static str) {
    match major {
        3 => ("^3.0", "^8.1", "^8.0|^9.0", "12.*"),
        4 => ("^4.0", "^8.2", "^9.0|^10.0", "12.*"),
        _ => ("^5.0", "^8.2", "^10.0|^11.0", "13.*"),
    }
}

fn tests_yml(branch: &str, major: i64) -> String {
    render(
        include_str!("../stubs/tests.yml"),
        &[("BRANCH", branch), ("LARAVEL", filament_versions(major).3)],
    )
}

#[allow(clippy::too_many_arguments)] // ponytail: mirrors Scaffold::filamentComposerJson's signature
fn composer_json(
    vendor: &str,
    package: &str,
    namespace: &str,
    service_provider: &str,
    description: &str,
    major: i64,
    author: &str,
    email: &str,
    keywords: Vec<String>,
    extra_require: &Map<String, Value>,
) -> Value {
    let (filament, php, testbench, _) = filament_versions(major);
    let keywords = if keywords.is_empty() {
        vec![
            "laravel".to_string(),
            "filament".into(),
            "filament-plugin".into(),
            package.into(),
        ]
    } else {
        keywords
    };
    let mut require = Map::new();
    require.insert("php".into(), php.into());
    require.insert("filament/filament".into(), filament.into());
    require.insert("spatie/laravel-package-tools".into(), "^1.16".into());
    // array_merge: existing keys keep their position, new ones append.
    require.extend(extra_require.clone());

    json!({
        "name": format!("{vendor}/{package}"),
        "description": description,
        "keywords": keywords,
        "homepage": format!("https://github.com/{vendor}/{package}"),
        "license": "MIT",
        "type": "library",
        "authors": [{"name": author, "email": email, "role": "Developer"}],
        "require": require,
        "require-dev": {
            "orchestra/testbench": testbench,
            "pestphp/pest": "^3.0|^4.0",
            "larastan/larastan": "^2.0|^3.0",
            "laravel/pint": "^1.0",
        },
        "autoload": {"psr-4": {format!("{namespace}\\"): "src/"}},
        "autoload-dev": {"psr-4": {format!("{namespace}\\Tests\\"): "tests/"}},
        "scripts": {
            "test": "vendor/bin/pest",
            "test-coverage": "vendor/bin/pest --coverage",
            "format": "vendor/bin/pint",
            "analyse": "vendor/bin/phpstan analyse",
        },
        "config": {
            "sort-packages": true,
            "allow-plugins": {"pestphp/pest-plugin": true},
        },
        "extra": {
            "laravel": {"providers": [format!("{namespace}\\{service_provider}")]},
        },
        "minimum-stability": "dev",
        "prefer-stable": true,
    })
}

/// `"git {cmd}"` in `dir`, logged like the PHP version (`git add . ok`, `... FAILED: <stderr>`).
fn git(run: &mut Run, dir: &str, display: &str, argv: &[&str], dry_run: bool) -> String {
    if dry_run {
        return format!("(dry-run) git {display}");
    }
    let mut args = vec!["git"];
    args.extend_from_slice(argv);
    let r = run(&Cmd::new(dir, &args));
    if r.ok {
        format!("git {display} ok")
    } else {
        format!("git {display} FAILED: {}", php_trim(&r.err))
    }
}

fn split_vendor_package<'a>(out: &Out, vendor_package: &'a str) -> Option<(&'a str, &'a str)> {
    let split = vendor_package.split_once('/');
    if split.is_none() {
        out.error(&format!("Expected vendor/package, got: {vendor_package}"));
    }
    split
}

fn create(out: &Out, run: &mut Run, args: &CreateArgs) -> Result<bool, String> {
    let Some((vendor, package)) = split_vendor_package(out, &args.vendor_package) else {
        return Ok(false);
    };
    let description = args.description.as_deref().unwrap_or("");
    let dry_run = args.dry_run;

    let from = php_int(&args.filament_version);
    if !(MIN_FILAMENT..=MAX_FILAMENT).contains(&from) {
        out.error(&format!(
            "--filament-version must be between {MIN_FILAMENT} and {MAX_FILAMENT}, got: {from}"
        ));
        return Ok(false);
    }
    let to = args
        .to_filament_version
        .as_deref()
        .map_or(MAX_FILAMENT, php_int);
    if !(MIN_FILAMENT..=MAX_FILAMENT).contains(&to) {
        out.error(&format!(
            "--to-filament-version must be between {MIN_FILAMENT} and {MAX_FILAMENT}, got: {to}"
        ));
        return Ok(false);
    }
    if to < from {
        out.error("--to-filament-version must be >= --filament-version");
        return Ok(false);
    }

    let plan: Vec<(String, i64)> = if args.all_branches {
        (from..=to)
            .enumerate()
            .map(|(i, major)| (format!("{}.x", i + 1), major))
            .collect()
    } else {
        vec![(args.branch.clone(), from)]
    };
    let branch_names: Vec<&str> = plan.iter().map(|(b, _)| b.as_str()).collect();

    let namespace = args
        .namespace
        .as_deref()
        .unwrap_or("")
        .trim_matches('\\')
        .to_string();
    let namespace = if truthy(&namespace) {
        namespace
    } else {
        root_namespace(&namespaces(), vendor, package)
    };
    let class = last_segment(&namespace);
    let service_provider = format!("{class}ServiceProvider");
    let plugin_class = format!("{class}Plugin");

    let keywords = list(args.keywords.as_deref());
    let mut extra_require = Map::new();
    for dep in list(args.require.as_deref()) {
        let (name, constraint) = dep.split_once(':').unwrap_or((&dep, "*"));
        extra_require.insert(php_trim(name).into(), php_trim(constraint).into());
    }

    let author = or(args.author.as_deref(), || {
        let git = git_config(run, "user.name");
        if truthy(&git) {
            git
        } else {
            "Jefferson Gonçalves".into()
        }
    });
    let email = or(args.email.as_deref(), || git_config(run, "user.email"));
    let year = year().to_string();

    let dir = or(args.path.as_deref(), || {
        let cwd = std::env::current_dir().unwrap_or_default();
        format!("{}{}{package}", cwd.display(), std::path::MAIN_SEPARATOR)
    });

    let mut files: Vec<String> = Vec::new();
    let mut write = |relative: &str, content: &str, force: bool| -> Result<(), String> {
        let path = format!("{dir}/{relative}");
        if !force && Path::new(&path).exists() {
            files.push(format!("skip (exists) {relative}"));
            return Ok(());
        }
        let label = match (force, dry_run) {
            (true, true) => "write (force, dry-run)",
            (false, true) => "write (dry-run)",
            (true, false) => "write (force)",
            (false, false) => "write",
        };
        if !dry_run {
            if let Some(parent) = Path::new(&path).parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("{path}: {e}"))?;
            }
            std::fs::write(&path, content).map_err(|e| format!("{path}: {e}"))?;
        }
        files.push(format!("{label} {relative}"));
        Ok(())
    };
    let mut git_log: Vec<String> = Vec::new();
    let mut git_run = |display: &str, argv: &[&str]| -> Result<(), String> {
        if !dry_run {
            std::fs::create_dir_all(&dir).map_err(|e| format!("{dir}: {e}"))?;
        }
        git_log.push(git(run, &dir, display, argv, dry_run));
        Ok(())
    };

    let title = class;
    let workflow_branches = [branch_names.as_slice(), &["main"]].concat().join(", ");
    let vars = [
        ("NAMESPACE", namespace.as_str()),
        ("SP", service_provider.as_str()),
        ("PLUGIN", plugin_class.as_str()),
        ("PACKAGE", package),
        ("VENDOR", vendor),
        ("TITLE", title),
        ("DESCRIPTION", description),
        ("AUTHOR", author.as_str()),
        ("YEAR", year.as_str()),
        ("BRANCHES", workflow_branches.as_str()),
    ];
    let stub = |template: &str| render(template, &vars);

    for (i, (branch, major)) in plan.iter().enumerate() {
        if i == 0 {
            write(
                ".editorconfig",
                include_str!("../stubs/editorconfig"),
                false,
            )?;
            write(
                ".gitattributes",
                include_str!("../stubs/gitattributes"),
                false,
            )?;
            write(".gitignore", include_str!("../stubs/gitignore"), false)?;
            write(
                "LICENSE.md",
                &stub(include_str!("../stubs/LICENSE.md")),
                false,
            )?;
            write("CHANGELOG.md", include_str!("../stubs/CHANGELOG.md"), false)?;
            write(
                "phpstan.neon.dist",
                include_str!("../stubs/phpstan.neon.dist"),
                false,
            )?;
            write(
                "phpunit.xml.dist",
                &stub(include_str!("../stubs/phpunit.xml.dist")),
                false,
            )?;
            write(
                "README.md",
                &stub(include_str!("../stubs/README.md")),
                false,
            )?;
            write(
                &format!("config/{package}.php"),
                "<?php\n\nreturn [\n];\n",
                false,
            )?;
            write(
                "tests/Pest.php",
                &stub(include_str!("../stubs/Pest.php")),
                false,
            )?;
            write(
                "tests/Fixtures/TestPanelProvider.php",
                &stub(include_str!("../stubs/TestPanelProvider.php")),
                false,
            )?;
            write(
                "tests/TestCase.php",
                &stub(include_str!("../stubs/TestCase.php")),
                false,
            )?;
            write(
                &format!("src/{service_provider}.php"),
                &stub(include_str!("../stubs/ServiceProvider.php")),
                false,
            )?;
            write(
                &format!("src/{plugin_class}.php"),
                &stub(include_str!("../stubs/Plugin.php")),
                false,
            )?;
            write(
                ".github/workflows/pint.yml",
                &stub(include_str!("../stubs/pint.yml")),
                false,
            )?;
            write(
                ".github/workflows/phpstan.yml",
                &stub(include_str!("../stubs/phpstan.yml")),
                false,
            )?;
            write(
                ".github/workflows/update-changelog.yml",
                include_str!("../stubs/update-changelog.yml"),
                false,
            )?;
            write(
                ".github/workflows/dependabot-auto-merge.yml",
                include_str!("../stubs/dependabot-auto-merge.yml"),
                false,
            )?;
            if !args.no_git {
                git_run("init -q", &["init", "-q"])?;
                git_run(
                    &format!("checkout -q -B {branch}"),
                    &["checkout", "-q", "-B", branch],
                )?;
            }
        } else if !args.no_git {
            git_run(
                &format!("checkout -q -b {branch}"),
                &["checkout", "-q", "-b", branch],
            )?;
        }

        let composer = composer_json(
            vendor,
            package,
            &namespace,
            &service_provider,
            description,
            *major,
            &author,
            &email,
            keywords.clone(),
            &extra_require,
        );
        write("composer.json", &(php_json(&composer) + "\n"), true)?;
        write(
            ".github/workflows/tests.yml",
            &tests_yml(branch, *major),
            true,
        )?;

        if !dry_run {
            let _ = std::fs::remove_file(format!("{dir}/composer.lock"));
        }

        if !args.no_git {
            git_run("add .", &["add", "."])?;
            let msg = if i == 0 {
                format!("feat: scaffold plugin structure ({branch}, Filament v{major})")
            } else {
                format!("feat: upgrade to Filament v{major} compatibility")
            };
            git_run(
                &format!("commit -q -m \"{msg}\""),
                &["commit", "-q", "-m", &msg],
            )?;
        }
    }

    out.info(&format!(
        "{}Scaffolded {vendor}/{package} at {dir} (branches: {})",
        if dry_run { "[dry-run] " } else { "" },
        branch_names.join(", ")
    ));
    for line in &files {
        println!("  {line}");
    }
    for line in &git_log {
        println!("  git: {line}");
    }
    println!();
    out.info("Next steps:");
    for step in [
        "write the plugin, commit it on every branch".to_string(),
        format!("filament-plugin verify --path={dir}"),
        format!(
            "filament-plugin publish {vendor}/{package} --path={dir} --topics=laravel,filament,filament-plugin"
        ),
    ] {
        println!("  - {step}");
    }
    Ok(true)
}

fn branch(out: &Out, run: &mut Run, args: &BranchArgs) -> Result<bool, String> {
    let Some((vendor, package)) = split_vendor_package(out, &args.vendor_package) else {
        return Ok(false);
    };
    let branch = args.branch.as_deref().unwrap_or("");
    let dry_run = args.dry_run;

    if branch.is_empty() {
        out.error("--branch=NAME is required");
        return Ok(false);
    }
    let raw_version = args.filament_version.as_deref().unwrap_or("");
    let version = php_int(raw_version);
    if !truthy(raw_version) || !(MIN_FILAMENT..=MAX_FILAMENT).contains(&version) {
        out.error(&format!(
            "--filament-version must be between {MIN_FILAMENT} and {MAX_FILAMENT}"
        ));
        return Ok(false);
    }
    let dir = args.path.as_deref().unwrap_or("");
    if !truthy(dir) || !Path::new(&format!("{dir}/.git")).is_dir() {
        out.error("--path=DIR is required and must be an existing git repo");
        return Ok(false);
    }

    // Only used when the repo has no composer.json to merge over: an
    // existing one keeps its own autoload/extra untouched.
    let namespace = root_namespace(&namespaces(), vendor, package);
    let service_provider = format!("{}ServiceProvider", last_segment(&namespace));

    let mut git_log = Vec::new();
    if let Some(from) = args.from.as_deref().filter(|f| truthy(f)) {
        git_log.push(git(
            run,
            dir,
            &format!("checkout -q {from}"),
            &["checkout", "-q", from],
            dry_run,
        ));
    }
    git_log.push(git(
        run,
        dir,
        &format!("checkout -q -b {branch}"),
        &["checkout", "-q", "-b", branch],
        dry_run,
    ));

    let composer_path = format!("{dir}/composer.json");
    let fresh = composer_json(
        vendor,
        package,
        &namespace,
        &service_provider,
        "",
        version,
        "",
        "",
        Vec::new(),
        &Map::new(),
    );
    // A branch is a version bump, not a fresh scaffold: keep whatever the source
    // branch already declared and patch only the constraints the Filament major moves.
    let existing = std::fs::read_to_string(&composer_path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .map(php_decode)
        .and_then(php_array);
    let composer = match existing {
        Some(existing) => {
            let pick = |section: &str, keys: &[&str]| {
                let mut m = Map::new();
                for k in keys {
                    m.insert(k.to_string(), fresh[section][k].clone());
                }
                Value::Object(m)
            };
            let mut patch = Map::new();
            patch.insert(
                "require".into(),
                pick("require", &["php", "filament/filament"]),
            );
            patch.insert(
                "require-dev".into(),
                pick("require-dev", &["orchestra/testbench"]),
            );
            Value::Object(replace_recursive(existing, patch))
        }
        None => fresh,
    };

    let mut files = Vec::new();
    if dry_run {
        files.push("write (force, dry-run) composer.json");
        files.push("write (force, dry-run) .github/workflows/tests.yml");
    } else {
        std::fs::write(&composer_path, php_json(&composer) + "\n")
            .map_err(|e| format!("{composer_path}: {e}"))?;
        files.push("write (force) composer.json");
        let workflows = format!("{dir}/.github/workflows");
        std::fs::create_dir_all(&workflows).map_err(|e| format!("{workflows}: {e}"))?;
        std::fs::write(format!("{workflows}/tests.yml"), tests_yml(branch, version))
            .map_err(|e| format!("{workflows}/tests.yml: {e}"))?;
        files.push("write (force) .github/workflows/tests.yml");
        let _ = std::fs::remove_file(format!("{dir}/composer.lock"));
    }

    git_log.push(git(run, dir, "add .", &["add", "."], dry_run));
    let msg = format!("feat: upgrade to Filament v{version} compatibility");
    git_log.push(git(
        run,
        dir,
        &format!("commit -q -m \"{msg}\""),
        &["commit", "-q", "-m", &msg],
        dry_run,
    ));

    out.info(&format!(
        "{}Branch {branch} added to {vendor}/{package} at {dir}",
        if dry_run { "[dry-run] " } else { "" }
    ));
    for line in &files {
        println!("  {line}");
    }
    for line in &git_log {
        println!("  git: {line}");
    }
    println!();
    out.info("Next steps:");
    for step in [
        "rm -f composer.lock && composer install".to_string(),
        "vendor/bin/pest".into(),
        format!("git push -u origin {branch}"),
    ] {
        println!("  - {step}");
    }
    Ok(true)
}

fn self_update(out: &Out, check: bool) -> bool {
    let current = env!("CARGO_PKG_VERSION");
    out.info(&format!("Current version: <comment>{current}</comment>"));

    let releases = match self_update::backends::github::Update::configure()
        .repo_owner(REPO_OWNER)
        .repo_name(REPO_NAME)
        .bin_name("filament-plugin")
        .current_version(current)
        .build()
        .and_then(|u| u.get_latest_release())
    {
        Ok(r) => r,
        Err(e) => {
            out.error(&format!("Failed to fetch latest release from GitHub: {e}"));
            return false;
        }
    };
    let Some(release) = releases.latest() else {
        out.error("Invalid release data from GitHub.");
        return false;
    };
    let latest = release.version().trim_start_matches('v').to_string();

    if !self_update::version::bump_is_greater(current, &latest).unwrap_or(false) {
        out.info("You are already using the latest version.");
        return true;
    }
    out.info(&format!(
        "A new version is available: <comment>{latest}</comment>"
    ));
    if check {
        return true;
    }

    let target = self_update::get_target();
    let ext = if cfg!(windows) { "zip" } else { "tar.gz" };
    let asset_name = format!("{REPO_NAME}-{latest}-{target}.{ext}");
    let Some(asset) = release.assets().iter().find(|a| a.name() == asset_name) else {
        out.error(&format!(
            "Release asset {asset_name} not found in the latest release."
        ));
        return false;
    };

    let result = (|| -> Result<(), String> {
        let tmp = std::env::temp_dir().join(format!("filament_plugin_{}", std::process::id()));
        std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
        let archive = tmp.join(&asset_name);
        out.task("Downloading update", || {
            let mut file = std::fs::File::create(&archive).map_err(|e| e.to_string())?;
            self_update::Download::from_url(asset.download_url())
                .request_header("Accept", "application/octet-stream")
                .download_to(&mut file)
                .map_err(|e| format!("Failed to download the update: {e}"))
        })?;
        let bin = format!("filament-plugin{}", std::env::consts::EXE_SUFFIX);
        let replaced = out.task("Replacing binary", || {
            self_update::Extract::from_source(&archive)
                .extract_file(&tmp, &bin)
                .map_err(|e| format!("Failed to extract the update: {e}"))?;
            self_replace::self_replace(tmp.join(&bin))
                .map_err(|e| format!("Failed to replace the binary: {e}"))
        });
        let _ = std::fs::remove_dir_all(&tmp);
        replaced
    })();

    if let Err(e) = result {
        out.error(&e);
        return false;
    }
    println!();
    out.info(&format!(
        "Successfully updated to <comment>{latest}</comment>."
    ));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studly_matches_php() {
        assert_eq!(studly("cep-field"), "CepField");
        assert_eq!(studly("foo_bar baz"), "FooBarBaz");
        assert_eq!(studly(""), "");
    }

    #[test]
    fn root_namespace_nests_under_filament() {
        let empty = Map::new();
        assert_eq!(
            root_namespace(&empty, "acme", "filament-cep-field"),
            "Acme\\Filament\\CepField"
        );
        assert_eq!(
            root_namespace(&empty, "acme", "filament-"),
            "Acme\\Filament\\Plugin"
        );
        assert_eq!(
            root_namespace(&empty, "acme", "widget"),
            "Acme\\Filament\\Widget"
        );
        let mut map = Map::new();
        map.insert("jeffersongoncalves".into(), "JeffersonGoncalves".into());
        assert_eq!(
            root_namespace(&map, "JeffersonGoncalves", "filament-ban"),
            "JeffersonGoncalves\\Filament\\Ban"
        );
    }

    #[test]
    fn php_int_casts_like_php() {
        assert_eq!(php_int("4"), 4);
        assert_eq!(php_int(" 5abc"), 5);
        assert_eq!(php_int("-3"), -3);
        assert_eq!(php_int("abc"), 0);
        assert_eq!(php_int(""), 0);
        assert_eq!(php_int("3.x"), 3);
    }

    #[test]
    fn render_is_single_pass() {
        let vars = [("A", "{B}"), ("B", "b")];
        assert_eq!(render("{A}-{B}-{C}-${{ x }}", &vars), "{B}-b-{C}-${{ x }}");
    }

    #[test]
    fn json_escapes_like_php() {
        let v = json!({"d": "a/\"b\"\\ é\u{2028}"});
        assert_eq!(
            php_json(&v),
            "{\n    \"d\": \"a/\\\"b\\\"\\\\ é\\u2028\"\n}"
        );
    }

    #[test]
    fn replace_recursive_keeps_order_and_appends() {
        let base = php_array(php_decode(json!({"a": {"x": 1, "y": 2}, "e": {}}))).unwrap();
        let patch =
            php_array(json!({"a": {"y": 3, "z": 4}, "e": {"k": 5}, "n": {"m": 6}})).unwrap();
        assert_eq!(
            Value::Object(replace_recursive(base, patch)),
            json!({"a": {"x": 1, "y": 3, "z": 4}, "e": {"k": 5}, "n": {"m": 6}})
        );
    }

    #[test]
    fn year_is_sane() {
        assert!(year() >= 2026);
    }
}
