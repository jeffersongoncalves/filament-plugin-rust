![filament-plugin-rust](banners/filament-plugin-rust.png)

# filament-plugin-rust

Scaffold, verify and publish open-source Filament plugins with **multi-branch** git already configured. `filament-plugin create vendor/package` writes the mechanical, repeatable part of a Spatie-style Filament plugin on the version branch(es) it belongs on (never `main`), `filament-plugin verify` runs Pint, PHPStan and Pest on every branch, and `filament-plugin publish` takes it to GitHub releases and Packagist. Fully non-interactive: every input is an argument or a flag, so an AI agent or a script can drive it as easily as a human.

```console
> filament-plugin create jeffersongoncalves/filament-settings "Runtime settings panel for Filament" --all-branches

   INFO  Scaffolded jeffersongoncalves/filament-settings at D:\code\filament-settings (branches: 1.x, 2.x, 3.x).

  write .editorconfig
  ...
  write src/SettingsServiceProvider.php
  write src/SettingsPlugin.php
  ...
  git: git commit -q -m "feat: upgrade to Filament v5 compatibility" ok
```

It replaces [filament-plugin-cli](https://github.com/jeffersongoncalves/filament-plugin-cli), the PHP version: same `filament-plugin` command, byte-identical generated files, no PHP runtime needed to run it.

## Install

**Scoop**

```console
scoop bucket add filament-plugin-rust https://github.com/jeffersongoncalves/filament-plugin-rust
scoop install filament-plugin-rust
```

**winget**

```console
winget install JeffersonGoncalves.FilamentPluginRust
```

**Cargo**

```console
cargo install jeffersongoncalves-filament-plugin-rust
```

**Download**: grab the archive for your machine from [Releases](https://github.com/jeffersongoncalves/filament-plugin-rust/releases) (`x86_64-pc-windows-msvc` for most PCs, `aarch64-pc-windows-msvc` for ARM) and put `filament-plugin.exe` in a folder on your `PATH`. Linux (static musl) and macOS builds are there too.

Coming from filament-plugin-cli? Run `composer global remove jeffersongoncalves/filament-plugin-cli` first so the two `filament-plugin` commands don't clash.

Requirements: `git`. `verify` also needs `php` and `composer` (it runs the plugin's own Pint/PHPStan/Pest); `publish` needs an authenticated [`gh`](https://cli.github.com) and, unless `--no-packagist`, the [`packagist`](https://github.com/jeffersongoncalves/packagist-rust) CLI.

## Branches

Branch **naming** is always sequential (`1.x`, `2.x`, `3.x`, ...); which Filament major each one targets is chosen with `--filament-version`/`--to-filament-version`:

| Filament major | `filament/filament` | PHP | orchestra/testbench | CI Laravel |
|----------------|---------------------|-----|---------------------|------------|
| 3 | `^3.0` | `^8.1` | `^8.0\|^9.0` | `12.*` |
| 4 | `^4.0` | `^8.2` | `^9.0\|^10.0` | `12.*` |
| 5 | `^5.0` | `^8.2` | `^10.0\|^11.0` | `13.*` |

## Commands

### `create`: scaffold a plugin

```console
filament-plugin create vendor/package [description] [options]
filament-plugin create acme/filament-settings "Settings panel" --all-branches                        # 1.x v3, 2.x v4, 3.x v5
filament-plugin create acme/filament-settings "Settings panel" --all-branches --filament-version=4   # 1.x v4, 2.x v5
filament-plugin create acme/filament-settings "Settings panel" --filament-version=5                  # only 1.x on v5
```

| Option | |
|--------|--|
| `--branch=1.x` | branch name for the single-branch case (ignored with `--all-branches`) |
| `--filament-version=3` | Filament major (3, 4 or 5) for the starting/single branch |
| `--to-filament-version=5` | Filament major to end at with `--all-branches` |
| `--all-branches` | one branch per major, each built off the previous one |
| `--path=DIR` | target directory (default `./<package>`) |
| `--namespace=NS` | PSR-4 root namespace; its last segment names the Service Provider, Plugin class and README title |
| `--keywords=LIST` | comma-separated keywords (default `laravel,filament,filament-plugin,<package>`) |
| `--require=LIST` | extra runtime deps, comma-separated `name:constraint` (constraint defaults to `*`) |
| `--author="Name"` | default `git config user.name`, then `Jefferson Gonçalves` |
| `--email=EMAIL` | default `git config user.email` |
| `--no-git` | skip `git init` and the commits |
| `--dry-run` | print the planned files and git commands, write nothing |

Shared files that already exist are kept (`skip (exists)`); `composer.json` and `.github/workflows/tests.yml` are rewritten per branch.

What gets written: `composer.json`, Service Provider (`PackageServiceProvider`) and `Filament\Contracts\Plugin` stubs, `config/<package>.php`, `tests/TestCase.php` + `tests/Fixtures/TestPanelProvider.php` + `tests/Pest.php`, `phpstan.neon.dist`, `phpunit.xml.dist`, `.editorconfig`, `.gitattributes`, `.gitignore`, `LICENSE.md`, `CHANGELOG.md`, `README.md`, and the branch-scoped `tests` workflow plus `pint`, `phpstan`, `update-changelog` and `dependabot-auto-merge`.

### `branch`: add a Filament-version branch to an existing repo

```console
filament-plugin branch vendor/package --branch=4.x --filament-version=5 --path=. [--from=3.x] [--dry-run]
```

Keeps the source branch's `composer.json` (description, keywords, authors, extra deps) and bumps only `php`, `filament/filament` and `orchestra/testbench`; rewrites `tests.yml`; commits.

### `verify`: Pint, PHPStan and Pest on every branch

```console
filament-plugin verify --path=./filament-settings
filament-plugin verify --branches=2.x,3.x
filament-plugin verify --local=jeffersongoncalves/laravel-settings=../laravel-settings
```

| Option | |
|--------|--|
| `--path=DIR` | plugin repo (default: current directory); the working tree must be clean |
| `--branches=LIST` | branches to check (default: every `N.x` branch) |
| `--local=vendor/package=PATH` | install an unpublished dependency from a folder through a throwaway `composer.verify.json` (repeatable) |
| `--fix` | run Pint in fix mode; its changes are committed on their own branch (`style: apply Pint`, not pushed) |

Per branch: `composer update`, Pint, PHPStan (result cache cleared first) and Pest, then a summary table. Always returns to the branch you started on.

### `publish`: GitHub repo, releases and Packagist

```console
filament-plugin publish vendor/package --path=./filament-settings --topics=laravel,filament,settings
filament-plugin publish vendor/package --wait-for=jeffersongoncalves/laravel-settings:1.0.0
```

Creates the repo (wiki/projects off, topics, no homepage, release immutability on), pushes every `N.x` branch, makes the highest one the default branch, cuts `N.0.0` on each branch (only the highest `--latest`) and submits to Packagist. Safe to re-run: anything that already exists is skipped.

| Option | |
|--------|--|
| `--path=DIR` | plugin repo (default: current directory) |
| `--description=TEXT` | GitHub description (default: `composer.json` description of the highest branch) |
| `--topics=LIST` | comma-separated GitHub topics |
| `--wait-for=vendor/package:version` | poll Packagist until that version exists before releasing (repeatable) |
| `--wait-timeout=900` | seconds to wait for each `--wait-for` package |
| `--notes=TEXT` | release notes (default `First release for Filament N.x.`) |
| `--private` | create a private repository |
| `--no-packagist` | skip `packagist submit` |
| `--dry-run` | print the commands, run nothing |

### `self-update`: update the binary

```console
filament-plugin self-update           # download the latest release and replace filament-plugin
filament-plugin self-update --check   # only check
```

If you installed with Scoop, winget or Cargo, update through them instead so they keep track of the version.

## Namespace

The `filament-` prefix moves into its own segment, so the classes don't repeat it:

| Package | Namespace | Classes |
|---------|-----------|---------|
| `acme/filament-widget` | `Acme\Filament\Widget` | `WidgetServiceProvider`, `WidgetPlugin` |
| `jeffersongoncalves/filament-cep-field` | `Jeffersongoncalves\Filament\CepField` | `CepFieldServiceProvider`, `CepFieldPlugin` |

Studly-casing can't see word boundaries inside one lowercase word (`jeffersongoncalves` becomes `Jeffersongoncalves`). Teach it once in `~/.package/vendornamespace.json` (override the location with `PACKAGE_NAMESPACES_FILE`), the same file laravel-package reads:

```json
{
    "jeffersongoncalves": "JeffersonGoncalves",
    "cep-field": "CEPField"
}
```

Lookups are per whole slug and case-insensitive; unlisted slugs fall back to studly. `--namespace` still wins for one-offs.

## Exit codes

| Code | |
|------|--|
| 0 | success |
| 1 | invalid input (bad `vendor/package`, Filament version out of range, missing option, not a git repo, dirty tree), a failed check in `verify`, a failed command in `publish`, a self-update failure, or a usage error |

Colours are on in a terminal; `NO_COLOR=1` turns them off.

## Development

```console
cargo test
cargo clippy --all-targets -- -D warnings
cargo build --release      # target/release/filament-plugin(.exe)
```

`tests/fixtures/` holds plugins and output generated by the PHP filament-plugin-cli 1.3.2; the tests check the Rust output against them byte for byte. Templates live in `stubs/` and are embedded in the binary.

Releases: bump `version` in `Cargo.toml`, commit, then push a tag with the same version (`git tag 0.2.0 && git push origin 0.2.0`). The workflow builds every target, publishes the release with all archives, and updates the Scoop manifest.

## License

MIT. See [LICENSE.md](LICENSE.md).
