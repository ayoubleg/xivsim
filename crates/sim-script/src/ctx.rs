//! Access to the world from native functions (02 §12).
//!
//! During a script call the host pushes a frame holding `&mut World`, `&RunDefs` and the host data as raw pointers in a
//! thread-local stack; each native borrows the world only for its own body through [`with_world`], never while calling
//! back into script code. A second simultaneous borrow is refused (it can only come from a bug of this crate).
//! This is the only `unsafe` of the crate.

use std::cell::RefCell;

use xivsim_sim_core::{RunDefs, ScriptTarget, World};

use crate::convert::{err, NativeResult};
use crate::host::Shared;

#[derive(Clone, Copy)]
struct FrameData {
    world: *mut World,
    defs: *const RunDefs,
    shared: *const Shared,
    info: FrameInfo,
    borrowed: bool,
}

/// What a native may ask about the running call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameInfo {
    pub phase: usize,
    pub target: ScriptTarget,
    /// inside `strat_value` (02 §3.4): any native that changes the world is refused
    pub read_only: bool,
}

thread_local! {
    static FRAMES: RefCell<Vec<FrameData>> = const { RefCell::new(Vec::new()) };
}

/// Pops the frame when dropped.
pub struct FrameGuard(());

impl Drop for FrameGuard {
    fn drop(&mut self) {
        FRAMES.with(|f| {
            f.borrow_mut().pop();
        });
    }
}

/// Pushes a frame for the duration of one script call. The pointers must stay valid until the guard is dropped: the
/// caller holds `&mut World` for that whole time and does not touch it.
pub fn enter(world: *mut World, defs: *const RunDefs, shared: *const Shared, info: FrameInfo) -> FrameGuard {
    FRAMES.with(|f| f.borrow_mut().push(FrameData { world, defs, shared, info, borrowed: false }));
    FrameGuard(())
}

fn top() -> NativeResult<FrameData> {
    FRAMES.with(|f| f.borrow().last().copied()).map(Ok).unwrap_or_else(|| err("no script call is running"))
}

pub fn info() -> NativeResult<FrameInfo> {
    top().map(|f| f.info)
}

/// Same world/defs/host as the current frame, with other call info (strat_value).
pub fn enter_nested(info: FrameInfo) -> NativeResult<FrameGuard> {
    let t = top()?;
    if t.borrowed {
        return err("internal: nested script call while the world is borrowed");
    }
    Ok(enter(t.world, t.defs, t.shared, info))
}

/// Borrows the world for the body of one native.
pub fn with_world<R>(f: impl FnOnce(&mut World, &RunDefs, &Shared, FrameInfo) -> NativeResult<R>) -> NativeResult<R> {
    let t = FRAMES.with(|fr| {
        let mut fr = fr.borrow_mut();
        let Some(t) = fr.last_mut() else { return Err("no script call is running".to_string()) };
        if t.borrowed {
            return Err("internal: the world is already borrowed (nested native borrow)".to_string());
        }
        t.borrowed = true;
        Ok(*t)
    });
    let t = match t {
        Ok(t) => t,
        Err(m) => return err(m),
    };
    struct Release;
    impl Drop for Release {
        fn drop(&mut self) {
            FRAMES.with(|fr| {
                if let Some(t) = fr.borrow_mut().last_mut() {
                    t.borrowed = false;
                }
            });
        }
    }
    let _release = Release;
    // SAFETY: the frame was pushed by `ScriptHost` with pointers to a `World`, `RunDefs` and `Shared` that outlive the
    // call (see `enter`); the `borrowed` flag guarantees that no other reference to the world is handed out while this
    // one lives, and natives never re-enter script code inside `f`.
    let (w, d, s) = unsafe { (&mut *t.world, &*t.defs, &*t.shared) };
    f(w, d, s, t.info)
}

/// Read-only access to the static data (no world borrow): pure geometry natives and strat data.
pub fn with_static<R>(f: impl FnOnce(&RunDefs, &Shared, FrameInfo) -> NativeResult<R>) -> NativeResult<R> {
    let t = top()?;
    // SAFETY: same lifetime argument as `with_world`; `RunDefs` and `Shared` are never mutated during a call.
    let (d, s) = unsafe { (&*t.defs, &*t.shared) };
    f(d, s, t.info)
}

/// Natives reserved to the mechanics set (02 §5: "not allowed in a strat script").
pub fn mech_only(name: &str) -> NativeResult<FrameInfo> {
    let i = info()?;
    if i.target == ScriptTarget::Strat {
        return err(format!("{name}: not allowed in a strat script"));
    }
    Ok(i)
}

/// Natives that change the world (refused inside `strat_value`, 02 §3.4).
pub fn mutating(name: &str) -> NativeResult<FrameInfo> {
    let i = info()?;
    if i.read_only {
        return err(format!("{name}: not allowed in strat_value"));
    }
    Ok(i)
}

/// Both: mechanics only and mutating.
pub fn mech_mut(name: &str) -> NativeResult<FrameInfo> {
    mech_only(name)?;
    mutating(name)
}
