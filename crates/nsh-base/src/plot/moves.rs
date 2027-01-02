//! [`Moves`]: a mark's moves from one pose to the next with the plot's
//! `motion.update`, for marks whose poses are laid out in points for the
//! plot's size (a sankey's, a treemap's).

use nsh_core::{element::Timing, prelude::*};

use super::{PlotContext, pie::Pose};

/// The plot's `motion.update`, unless it moves at once (none, no
/// duration, or reduced motion).
pub(super) fn update_timing(plot: PlotContext) -> Option<Timing> {
    untracked(|| plot.motion.get().and_then(|m| m.update))
        .filter(|t| t.duration_ms > 0.0 && !reduce_motion())
}

/// A mark's moves to new poses (`motion.update`, d3's transitions of a
/// mark's attributes): the pose it draws, the one it moves from while a
/// move runs, and how far that has gone, on the platform's animator. A
/// change while a move runs moves on from where the mark is drawn then, as
/// `Pie`'s `Update` does: the move stops, the animator tells how far it had
/// gone, and the next one starts from the pose drawn there (the mark holds
/// still until the animator answers). The changes of one turn make one
/// move (the app changing two props of it together moves once), and the
/// plot's size changing moves nothing: a pose laid out in points for a new
/// size shows at once.
pub(super) struct Moves<P> {
    /// The pose it moves to, and the one it moves from while a move runs.
    shown: Signal<Option<(P, Option<P>)>>,
    progress: AnimatedValue,
}

impl<P> Clone for Moves<P> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<P> Copy for Moves<P> {}

impl<P: Pose> Moves<P> {
    /// Follows `pose`, moving to each new one with the plot's
    /// `motion.update` (at once without one, with reduced motion, or when
    /// the plot's size made it).
    pub(super) fn new(plot: PlotContext, pose: Memo<Option<P>>) -> Self {
        let owner = Owner::current();
        let shown = signal(None::<(P, Option<P>)>);
        let progress = animated_value(1.0);
        // The last pose and the plot's size it was laid out in, and how
        // many changes came: a stopped move's successor starts only if no
        // change came while the animator was asked how far it had gone.
        let last = stored(None::<(P, Size<Points>)>);
        let changes = stored(0_u32);
        let watcher = stored(None::<Spawned<()>>);
        let stop = move || {
            if let Some(prev) = watcher.replace(None) {
                prev.cancel();
            }
            if shown.with_untracked(|s| matches!(s, Some((_, Some(_))))) {
                progress.set(1.0);
            }
        };
        effect(move || {
            pose.with(|_| ());
            // Decided once the turn's changes are all in (a task runs
            // after the code that spawned it, and a newer run of this
            // effect cancels the one before): an app changing the rows
            // and the links together makes one move, not a move to the
            // rows with the old links first.
            spawn(async move {
                let to = pose.get_untracked();
                let size = plot.size.get_untracked();
                let before = last.replace(to.clone().map(|p| (p, size)));
                let Some(to) = to else {
                    stop();
                    if shown.with_untracked(Option::is_some) {
                        shown.set(None);
                    }
                    return;
                };
                let Some((before, was)) = before else {
                    return shown.set(Some((to, None)));
                };
                if before == to {
                    return;
                }
                let change = changes.with(|c| {
                    *c = c.wrapping_add(1);
                    *c
                });
                let Some(timing) = update_timing(plot).filter(|_| was == size) else {
                    stop();
                    return shown.set(Some((to, None)));
                };
                let (at, moving) = shown.with_untracked(|s| match s {
                    Some((at, from)) => (at.clone(), from.is_some()),
                    None => (before.clone(), false),
                });
                if !moving {
                    return Self::run(owner, shown, progress, watcher, at, to, timing);
                }
                progress.stop();
                let t = progress.value().await;
                if changes.get() != change {
                    // A newer change asks again.
                    return;
                }
                let at = shown.with_untracked(|s| match s {
                    Some((at, Some(from))) => from.lerp(at, t),
                    Some((at, None)) => at.clone(),
                    None => to.clone(),
                });
                Self::run(owner, shown, progress, watcher, at, to, timing);
            });
        });
        Moves { shown, progress }
    }

    /// Moves from `from` to `to` over `timing`.
    fn run(
        owner: Owner,
        shown: Signal<Option<(P, Option<P>)>>,
        progress: AnimatedValue,
        watcher: Stored<Option<Spawned<()>>>,
        from: P,
        to: P,
        timing: Timing,
    ) {
        shown.set(Some((to, Some(from))));
        progress.set(0.0);
        let end = progress.timing_with(1.0, timing);
        // Owned by the mark, not the effect run that started the move.
        let task = owner.run(|| {
            spawn(async move {
                // Stopped by a newer change: that one ends it.
                if end.await {
                    shown.update(|s| {
                        if let Some((_, from)) = s {
                            *from = None;
                        }
                    });
                }
            })
        });
        if let Some(prev) = watcher.replace(Some(task)) {
            prev.cancel();
        }
    }

    /// The pose it moves to and, while a move runs, the pose it moves from
    /// and how far it has gone.
    pub(super) fn shown(&self) -> Option<(P, Option<(P, AnimatedValue)>)> {
        let progress = self.progress;
        self.shown.with(|s| {
            s.as_ref()
                .map(|(to, from)| (to.clone(), from.clone().map(|from| (from, progress))))
        })
    }

    /// How far the move that runs has gone, 1 at rest.
    pub(super) fn progress(&self) -> AnimatedValue {
        self.progress
    }
}

#[cfg(test)]
mod tests {
    use nsh_core::animation::{AnimationOp, Easing};

    use super::*;

    #[derive(Clone, Copy, PartialEq)]
    struct Num(f32);
    impl Pose for Num {
        fn lerp(&self, to: &Self, t: f32) -> Self {
            Num(self.0 + (to.0 - self.0) * t)
        }
    }

    fn tag<T>(p: &str, s: Option<(Num, Option<T>)>) -> String {
        format!("{p}:{:?}", s.map(|(v, f)| (v.0 as i32, f.is_some())))
    }

    #[component]
    fn Probe() -> impl IntoElement {
        let plot = PlotContext::of("MovesTest").unwrap();
        let (input, step, shown) = (signal(Some(1.0_f32)), stored(0_u8), signal(None));
        let (p1, p2, watcher) = (animated_value(1.0), animated_value(1.0), stored(None));
        let (owner, (child, ())) = (Owner::current(), nsh_core::element::create_root(|| ()));
        let pose = computed(move || input.get().map(|v| Num(v + plot.size.get().width.0)));
        let moves = Moves::new(plot, pose);
        let t = |ms| Timing::new(ms, Easing::Linear);
        let act = move || match step.replace(step.get() + 1) {
            0 | 6 => input.set(Some(2.0)),
            1 => {
                spawn(async move {
                    input.set(Some(3.0));
                    input.set(Some(2.0));
                });
            }
            2 | 5 => input.set(Some(1.0)),
            3 => plot.size.set(Size::new(px(240.0), px(100.0))),
            4 | 7 => input.set(None),
            8 => Moves::run(child, shown, p1, watcher, Num(1.0), Num(2.0), t(100.0)),
            9 => child.dispose(),
            10 => Moves::run(owner, shown, p1, watcher, Num(1.0), Num(2.0), t(100.0)),
            11 => Moves::run(owner, shown, p2, watcher, Num(2.0), Num(3.0), t(300.0)),
            _ => {}
        };
        view()
            .child(view().on_press(act).child(text("Step")))
            .child(text(move || tag("m", moves.shown())))
            .child(text(move || tag("d", shown.get())))
    }

    #[component]
    fn Harness() -> impl IntoElement {
        let motion = crate::plot::PlotMotion {
            update: Some(Timing::new(300.0, Easing::Linear)),
            ..Default::default()
        };
        crate::plot::plot()
            .w(px(200.0))
            .h(px(100.0))
            .motion(motion)
            .child(probe())
    }

    #[test]
    fn scope_cancel_and_snap_manage_completion_and_progress() {
        let ops = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = ops.clone();
        let mut cfg = nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<Harness>());
        cfg.clock = nsh_engine::Clock::manual(std::time::SystemTime::now());
        let mut app = nsh_testing::Headless::start(cfg).unwrap();
        app.observe(move |_, b| {
            for item in &b.items {
                if let nsh_core::MountItem::Animation(op) = item {
                    seen.lock().unwrap().push(op.clone());
                }
            }
        });
        app.first_render().unwrap();
        app.pause_clock().unwrap();
        let mut go = |ms, expect: &str| {
            app.press("text:Step").unwrap();
            app.run_for(std::time::Duration::from_millis(ms)).unwrap();
            assert!(app.screen().shows(expect));
            std::mem::take(&mut *ops.lock().unwrap())
        };
        let Some(AnimationOp::Start { node, .. }) = go(50, "m:Some((202, true))").pop() else {
            panic!()
        };
        let set = AnimationOp::Set { node, value: 1.0 };
        go(350, "m:Some((202, false))");
        go(50, "m:Some((201, true))");
        assert!(go(0, "m:Some((241, false))").contains(&set));
        assert!(!go(0, "m:None").contains(&set));
        go(0, "m:Some((241, false))");
        go(50, "m:Some((242, true))");
        assert!(go(0, "m:None").contains(&set));
        go(50, "d:Some((2, true))");
        go(150, "d:Some((2, true))");
        go(50, "d:Some((2, true))");
        go(100, "d:Some((3, true))");
        go(250, "d:Some((3, false))");
    }
}
