# Performance

Agent OS is meant to cost almost nothing while you aren't using it. That is checked,
not hoped for: every pull request installs the change into a fresh Arch VM, logs in to
the desktop, lets it settle and measures it. A change that goes over a budget, or
starts a program in the session that has no budget, fails CI.

## What is measured

`scripts/perf` measures a running system over 30 seconds of idle:

| Metric | What | Where from |
|---|---|---|
| `boot` | kernel, initrd and userspace (not firmware or the boot loader) | `systemd-analyze time` |
| `login` | Enter at the login screen to the bar on screen (VM test only) | `scripts/vmtest` |
| `mem` | whole system: used memory; per program: PSS (shared pages split fairly) | `/proc/meminfo`, `smaps_rollup` |
| `cpu` | % of one core, all threads | `/proc/<pid>/stat` |
| `wake` | context switches per second, all threads: how often it wakes the CPU | `/proc/<pid>/task/*/status` |
| `size` | each installed Agent OS tool's binary (release, LTO, stripped) | `~/.local/bin` |

Programs are your session's processes, grouped by name. The command's own shell and
the terminal or ssh that runs it are left out.

## The budgets

[`tests/budgets.txt`](https://github.com/abzu-studio/agent-os/blob/main/tests/budgets.txt) holds one line per program and metric,
plus lines for the whole machine. CI runs twice: with the distro defaults, and with
every module on (lines marked `:all` apply there). Each run's full table is on the
workflow run's summary page and in its `vmtest-*` artifact.

Measured in CI with the first budgets (distro defaults / every module on):

| | defaults | every module |
|---|---|---|
| Login to the bar on screen | 2.1 s | 1.6 s |
| Memory used, whole VM | 700 MB | 828 MB |
| CPU at idle, whole VM | 0.6 % of a core | 0.6 % |
| Wakeups, whole VM | 86 /s | 116 /s |
| Top bar (`aosbar`) | 4.2 MB, 0.1 wakeups/s | same |
| Notification center (`aoslive`) | 1.3 MB, idle | same |
| Wallpaper (`keywall`) | 7.9 MB, idle | same |
| Largest tool binary (`aoslive`) | 1.4 MB | |

The VM renders in software and has a small screen, so on real hardware the
compositor and the wallpaper hold more memory (their buffers grow with the display),
and boot is faster than the VM image's.

## Changing a budget

- Made something cheaper? Lower its line in the same pull request, so it stays cheap.
- Adding a program that stays running? It needs a line, and the pull request says
  why it must run and what it costs.
- Going over? Find what grew first. Raise a line only with a reason in the pull
  request.

## On your machine

```sh
scripts/perf            # what your desktop costs right now (close busy apps first)
scripts/perf | scripts/perf check   # against the budgets; your own apps show as NO BUDGET
```

`scripts/lean wakeups` lists anything waking more than once a second, and
`scripts/lean` holds every service to the on-demand rule.
