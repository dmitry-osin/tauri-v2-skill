# Tauri v2 skill for Codex

[![Skill Security](https://github.com/dmitry-osin/tauri-v2-skill/actions/workflows/skill-security.yml/badge.svg?branch=main)](https://github.com/dmitry-osin/tauri-v2-skill/actions/workflows/skill-security.yml)

Use `$tauri-v2` to build, migrate, debug, review, and release Tauri 2 applications. The skill helps Codex trace a feature from a web frontend through Tauri’s inter-process communication (IPC) layer to the Rust code that handles it. It covers desktop apps and includes guidance for Android and iOS.

**Author** Dmitry Osin <d@osin.pro>

**License** [MIT](LICENSE)

**Skill version** [1.5.20](tauri-v2/README.md)

**Latest stable Tauri v2** [2.13.1](https://github.com/tauri-apps/tauri/releases/tag/tauri-v2.13.1) for the Rust `tauri` crate, checked on December 13, 2026.

The four example apps use Tauri 2.13.0. Their lockfiles preserve the [versions used for the examples](tauri-v2/references/testing-and-versions.md). In your project, the skill starts with the versions you have installed.

## Install the skill

Download [tauri-v2.zip](https://github.com/dmitry-osin/tauri-v2-skill/releases/latest/download/tauri-v2.zip) from the [latest release](https://github.com/dmitry-osin/tauri-v2-skill/releases/latest). Extract it directly into one of the [skill locations Codex scans](https://developers.openai.com/codex/skills/). The ZIP already contains the `tauri-v2/` folder. Choose one scope to avoid duplicate entries.

| Scope | Location of the installed file |
| --- | --- |
| One project | `<project>/.agents/skills/tauri-v2/SKILL.md` |
| All projects for your user account | `~/.agents/skills/tauri-v2/SKILL.md` |

### Install the latest release from the command line

These commands install the skill for your user account. For a project installation, run them from the project root and replace `$HOME/.agents/skills` with `./.agents/skills`. If you already have a `tauri-v2` folder there, move it aside first to preserve local changes.

**PowerShell**

```powershell
$skills = "$HOME/.agents/skills"
$zip = Join-Path ([System.IO.Path]::GetTempPath()) "tauri-v2-$([guid]::NewGuid()).zip"
Invoke-WebRequest -Uri "https://github.com/dmitry-osin/tauri-v2-skill/releases/latest/download/tauri-v2.zip" -OutFile $zip -ErrorAction Stop
Expand-Archive -LiteralPath $zip -DestinationPath $skills -ErrorAction Stop
Remove-Item -LiteralPath $zip
```

**macOS or Linux**

```sh
skills="$HOME/.agents/skills"
zip=$(mktemp) &&
  curl -fsSL https://github.com/dmitry-osin/tauri-v2-skill/releases/latest/download/tauri-v2.zip -o "$zip" &&
  mkdir -p "$skills" &&
  unzip -q "$zip" -d "$skills" &&
  rm "$zip"
```

If you already cloned this repository, copy the [tauri-v2](tauri-v2/) folder into your chosen skills directory. Keep the references, examples, scripts, and assets next to [SKILL.md](tauri-v2/SKILL.md). The skill itself needs no build step. The four runnable apps are optional and can stay in this repository.

## Use it in your project

Open your application repository in Codex. Type `$tauri-v2` to select the skill explicitly, then describe the behavior you want, the target platforms, and any constraints. Codex can also select the skill automatically for relevant Tauri tasks. If the skill does not appear after installation, restart Codex.

For example, to investigate a problem before making changes, try this prompt.

> $tauri-v2 The editor can open a Markdown file in development, but the packaged Windows app fails. Trace the call from TypeScript to Rust, compare the two configurations, and explain the cause before editing any files.

For an implementation task, specify what should happen in each window.

> $tauri-v2 Add a cancellable import to our React app. Show progress in the main window, keep the preview read-only, and test what happens if the user closes the app during an import.

For a migration, name the parts of the project you want to keep.

> $tauri-v2 Plan a migration from Tauri 1 to 2 on Windows and macOS. Keep Vite and our current package manager. Map the existing allowlist to v2 capabilities and flag any behavior that needs a native test.

The skill directs Codex to inspect the manifests, lockfiles, window labels, and configuration, then load the relevant guides. For changes, it asks Codex to report the affected files, permissions, checks performed, and any platform behavior that still needs verification.

## Find a guide

The [reference index](tauri-v2/references/README.md) lists all topics. These are useful starting points for common tasks.

| Task | Guides |
| --- | --- |
| Create a project or migrate from v1 | [Project setup](tauri-v2/references/project-setup.md) · [React and TypeScript](tauri-v2/references/react-and-typescript.md) |
| Connect a frontend to Rust | [IPC patterns](tauri-v2/references/ipc-patterns.md) · [Capabilities](tauri-v2/references/capabilities-reference.md) · [Plugin development](tauri-v2/references/plugin-development.md) |
| Handle documents and recover edits | [Document workflow](tauri-v2/references/document-workflow.md) · [Local storage](tauri-v2/references/local-storage.md) |
| Manage windows and background work | [Window integration](tauri-v2/references/window-integration.md) · [Lifecycle and cancellation](tauri-v2/references/lifecycle-and-jobs.md) |
| Handle mobile activities and document URIs | [Mobile runtime](tauri-v2/references/mobile-runtime.md) |
| Test and ship an app | [Native end-to-end tests](tauri-v2/references/native-e2e.md) · [Packaging](tauri-v2/references/production-packaging.md) · [Updates](tauri-v2/references/updater-distribution-reference.md) |

## Run an example

Install the [Tauri prerequisites for your platform](https://v2.tauri.app/start/prerequisites/) and Node.js with npm. The [CI workflow](.github/workflows/ci.yml) uses Node.js 24 and Rust 1.100.1.

From this repository’s root, run the following commands. Replace `demo` with another directory from the table to try a different app. In Windows PowerShell, use `npm.cmd` if script execution is restricted.

```sh
cd demo
npm ci --ignore-scripts --no-audit --no-fund
npm run tauri dev
```

| Directory | What to try |
| --- | --- |
| [demo](demo/) | Compare the Editor and Preview windows. The editor receives `Hello, Ada!`, version `0.1.0`, and a locale denial for French. All three preview calls should show **ACL denied**. |
| [workbench](workbench/) | In Two Notes, select **Run check** and edit the second note before the check finishes. The app should reject the stale result. Try cancelling the next check. |
| [desktop](desktop/) | In Desk Notes, open a disposable Markdown file and edit it. Wait for **Draft saved in SQLite**, then change the file in another editor. Try saving and use **Save As…** to keep a separate copy. |
| [inspector](inspector/) | The Metrics plugin counts two UTF-8 bytes for `é`, denies a request outside its scope, and rejects oversized input. The preview should deny all three calls. |

**Use disposable documents in Desk Notes.** The app writes real files and keeps an unencrypted recovery draft in SQLite. To keep drafts in memory, set `DESK_NOTES_SESSION_ONLY=1` before starting the first instance. This leaves existing data in place. Save any edits you want to keep before quitting.

## Verify the examples

Run the offline checks from the repository root with Python 3.11 or later. They use the standard library and inspect the skill’s documentation and code examples.

```sh
python tauri-v2/scripts/check_examples.py
python tauri-v2/scripts/test_examples.py
```

When changing a shared example, update both its [compact source](tauri-v2/examples/) and the runnable app. Run `npm ci --ignore-scripts`, `npm test`, and `npm run build` in each app directory. Then return to the repository root to compare the sources and check the built entry pages.

```sh
python tauri-v2/scripts/check_examples.py --demo demo --workbench workbench --desktop desktop --inspector inspector --built
python test_companions.py
```

For Rust tests, live WebView checks, and packaging commands, see the [testing guide](tauri-v2/references/testing-and-versions.md) and [CI workflow](.github/workflows/ci.yml). The [historical test results](evidence.json) include translated status messages. The recorded sizes and hashes refer to the original builds.

## Skill security

The [Skill Security workflow](.github/workflows/skill-security.yml) runs [Cisco AI Skill Scanner](https://github.com/cisco-ai-defense/skill-scanner) on the installable `tauri-v2/` directory on every push and pull request. It uses the balanced policy without an LLM or external scanning service.

Open the [workflow run](https://github.com/dmitry-osin/tauri-v2-skill/actions/workflows/skill-security.yml) for counts by severity and the `skill-security` SARIF artifact, retained for 30 days. Results also appear in [GitHub Code Scanning](https://github.com/dmitry-osin/tauri-v2-skill/security/code-scanning) except for pull requests from forks. A green badge means the workflow completed successfully. Review the findings separately. They do not block releases.

## Publish a skill release

Push a tag in the form `vMAJOR.MINOR.PATCH` matching the version in [SKILL.md](tauri-v2/SKILL.md). The [release workflow](.github/workflows/release.yml) packages only the committed `tauri-v2/` directory and runs both offline checks on the extracted ZIP. It then creates the GitHub release or attaches the ZIP to an existing release for that tag.
