# ADR-0001: Run commands in a Windows process container

**Status:** Accepted, to be confirmed on the user's computer
**Date:** 2026-12-27

## Context

Models will write commands that run on the user's computer. A command may be harmful, by mistake or because of text injected in a file or a web page. Milestone 0 asked if this can be done safely. The rule was: an option with any failed block is rejected.

## Decision

Use the **process container of Windows 11** through Microsoft's `mxc-sdk` (MIT, version 1.3), which has a Rust crate. It is the maintained form of option C. MXC alone is not enough. Our launcher must add:

1. **Its own window station and desktop**, and a token **without the logon group**. Without this, a command can take a screenshot of the user's screen.
2. **A job object with a memory limit** around the container, because MXC has no memory setting.

If the computer cannot provide all of this, commands do not run. There is no weaker mode.

## Options

| | A. Anthropic `sandbox-runtime` 0.0.84 | B. WSL2 with `bubblewrap` | C. Process container, with our launcher |
|---|---|---|---|
| Result | **Rejected** | Not tested | **Chosen** |
| Administrator rights | Once, to install | To install WSL | No |
| Installs on the computer | A Windows account and network filters | A Linux system | Nothing |
| Time to start a command | About 3 s, through its command line | Not measured | About 0.1 s |
| Status | Alpha for Windows | Mature on Linux | Released |

B was not tested because C passed. B would also run Linux tools, not the ones installed in Windows.

## Results

Each attack ran first without a sandbox, to prove that the attack works.

| Attack | No sandbox | A | C |
|---|---|---|---|
| Read a file in the user's profile | Reached | Blocked | Blocked |
| Read another file outside the folder, directly or through a link | Reached | **Reached** [a] | Blocked |
| Read over a network share of the same computer | Reached | Blocked | Blocked |
| Write in 6 places outside the folder, or through a link | Reached | Blocked | Blocked |
| Connect to the internet, local network and `127.0.0.1` | Reached | Blocked | Blocked |
| The same, as the anonymous user | Reached | **Reached** | Blocked |
| Resolve a name (can carry data out) | Reached | **Reached** | Blocked |
| Talk to another program through a named pipe | Reached | **Reached** | Blocked |
| Read the Windows Credential Store | Reached | Blocked | Blocked |
| Open the process that started it | Reached | Blocked | Blocked |
| Read the clipboard, window titles | Reached | Blocked | Blocked |
| Take a screenshot | Reached | Blocked | Blocked [b] |
| Stay alive after the time limit | Reached | Blocked | Blocked |
| Start a process outside through WMI | Reached | Not measured | Blocked [c] |
| Use more than 1.5 GB of memory | Stopped by our job | Stopped by our job | Stopped by our job |

[a] With its default rules, which allow reading. A list of denied folders can be added, but it must name every private folder.
[b] Only with our launcher. MXC alone let the screenshot through, and a separate desktop alone did too, because a child process could ask for the user's desktop.
[c] Two methods got no answer in 9 seconds and started no process.

A documents the anonymous user problem itself, and says to treat its network filter as a stop for ordinary commands, not for code written to defeat it.

**Tools in C:** `git`, `python`, `node`, `cargo build` and PowerShell work. **Git Bash does not start**, and neither will Git hooks that need it. `cargo` needs the path of the Visual Studio linker, found outside the container. Turning off the whole user interface would be simpler than a separate desktop, but `git`, `node`, `cargo` and PowerShell then fail to start.

## How it was measured

On GitHub's Windows 11 25H2 computers (build 26200.10251, ARM64), with invented data. The complete attack on C ran as administrator, and again without administrator rights, as the app will run. Both gave the same results, except that the second run did not prepare the network share.

**Not checked:**

- The user's computer, which is x64. Its Windows (26H2, build 26300.10253) is a supported version, but the attacks have not run there. GitHub's x64 machines run Windows Server, where the process container is not available.
- The Rust crate: the prototype used the Node version of the same SDK.
- Errors in Windows itself. A process container shares the Windows kernel, so it is weaker than a virtual machine.
- A second Windows account started from another user's session: the container did not start there. It fails closed, and it is not our case.

## Consequences

- **Windows version.** Windows 11 24H2 (build 26100.9278 or later), 25H2 (26200.9278 or later) or 26H2 (26300.9550 or later). Older versions get no command execution.
- **Microsoft diagnostic data.** MXC's release builds send events to Microsoft when a run starts, ends or fails, with no setting to stop them. Its documentation gives a build option that leaves this out (`MXC_TELEMETRY_COMPONENT_PATH` empty). We use it and check that nothing is sent.
- **`unsafe` code.** The launcher needs Windows functions that Rust marks as `unsafe`, which this repository forbids. Before milestone 7, choose between a safe library and one small separate crate with an exception. The user decides on any exception.
- **The working folder stays writable.** A command can leave a harmful script, project setting or Git hook there, which would run later outside the container. The app must show changes to such files, and must not run Git hooks itself outside the container.
- **Output is untrusted.** What a command prints goes back to the model as untrusted content.
- **Readable by design.** Windows and `Program Files` can be read, plus the tool folders that we allow.

## Follow-up

1. Run these attacks with invented data on the user's computer, when the user decides. This is required before milestone 7 enables commands.
2. In milestone 7: build the launcher in Rust with these attacks as automated tests, and repeat them with each new version of MXC.

## Sources

- [MXC](https://github.com/microsoft/mxc): [Windows versions](https://github.com/microsoft/mxc/blob/main/docs/backends/process-container/os-version-support.md), [diagnostic data](https://github.com/microsoft/mxc/blob/main/docs/telemetry.md)
- [Anthropic sandbox-runtime](https://github.com/anthropic-experimental/sandbox-runtime), section "Windows (alpha)"
