//! Killing a child and everything it started — one shape, one place (KES-51).
//!
//! The children Kestrel launches lead their own process group
//! (`process_group(0)`: `python::spawn_python`, `lsp::client`), so ending one of
//! them means killing the **group** and not just the process. A Python script
//! that shells out, or a language server that forks, leaves descendants behind
//! otherwise — and a descendant that outlives its editor is a leak the user
//! should never have to find with `pgrep` (`docs/adr-014-lsp-client.md` §7).
//!
//! There is exactly one implementation of that kill, so the rule cannot drift
//! between its callers.

/// Kills the process group led by `pid`, descendants included.
///
/// `pid` must be the process id of a child started with `process_group(0)`: that
/// makes it the **group id** of the group it leads, so `-pid` names exactly that
/// group and no other. Any other pid would address a group Kestrel never
/// created, and that is the caller's contract to keep.
///
/// The `libc::kill` call is the unsafe part: it takes a raw pid and a raw signal
/// and can check neither, so soundness rests on the caller. It holds here because
/// `pid` comes from `Child::id()` of a child this process spawned as a group
/// leader and the signal is the constant `SIGKILL`. A failure (`ESRCH`: the group
/// is already gone) is deliberately ignored — the goal is only that it is not
/// there, and it already is not.
#[cfg(unix)]
pub(crate) fn kill_process_group(pid: u32) {
    unsafe {
        libc::kill(-(pid as i32), libc::SIGKILL);
    }
}

/// v1 targets Linux (`AGENTS.md`); where there are no process groups the kill has
/// nothing to do and stopping a child is the caller's platform problem.
#[cfg(not(unix))]
pub(crate) fn kill_process_group(_pid: u32) {}
