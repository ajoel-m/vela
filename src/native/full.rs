use super::{picom, placement, polling, replace, workspaces, Home, Journal, CONFIG_LIMIT, TARGETS};
use crate::studio::recipe::{Edge, Opacity, Recipe, ResolvedBackend};
use std::fs;
use std::io::ErrorKind;

pub(super) struct Plan {
    config: &'static str,
    backup: &'static str,
    saved: String,
    create: bool,
    before: String,
    after: String,
}

impl Plan {
    pub(super) fn read(
        home: &Home,
        config: &'static str,
        backup: &'static str,
        header: &str,
        restore: bool,
        render: impl FnOnce(&str, &str) -> Result<String, String>,
    ) -> Result<Self, String> {
        let before = home.read(config)?;
        let (saved, create) = match fs::symlink_metadata(home.root.join(backup)) {
            Ok(_) => (home.read(backup)?, false),
            Err(e) if e.kind() == ErrorKind::NotFound && !restore => {
                (format!("{header}{before}"), true)
            }
            Err(e) => return Err(format!("{backup}: {e}")),
        };
        let original = saved
            .strip_prefix(header)
            .ok_or_else(|| format!("invalid backup: {backup}"))?;
        let after = render(original, &before).map_err(|e| format!("{config}: {e}"))?;
        if after.len() > CONFIG_LIMIT {
            return Err(format!("generated configuration too large: {config}"));
        }
        Ok(Self {
            config,
            backup,
            saved,
            create,
            before,
            after,
        })
    }

    fn check_backup(&self, home: &Home) -> Result<(), String> {
        if home.read(self.backup)? != self.saved {
            return Err(format!("backup changed: {}", self.backup));
        }
        Ok(())
    }

    fn check_before(&self, home: &Home) -> Result<(), String> {
        if home.read(self.config)? != self.before {
            return Err(format!("configuration changed: {}", self.config));
        }
        if self.create {
            match fs::symlink_metadata(home.root.join(self.backup)) {
                Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
                _ => Err(format!("unexpected or inaccessible backup: {}", self.backup)),
            }
        } else {
            self.check_backup(home)
        }
    }

    fn save(&self, home: &Home) -> Result<(), String> {
        self.check_before(home)?;
        if self.create {
            replace(&home.root.join(self.backup), &self.saved, 0o600)?;
        }
        self.check_backup(home)
    }

    fn verify(&self, home: &Home) -> Result<(), String> {
        if home.read(self.config)? != self.after {
            return Err(format!("configuration changed: {}", self.config));
        }
        self.check_backup(home)
    }

    pub(super) fn standalone(self, home: &Home, restore: bool) -> Result<(), String> {
        self.save(home)?;
        home.install(self.config, &self.before, &self.after)?;
        self.verify(home)?;
        if restore {
            fs::remove_file(home.root.join(self.backup))
                .map_err(|e| format!("cannot remove {}: {e}", self.backup))?;
        }
        Ok(())
    }
}

pub(super) fn plan(
    home: &Home,
    action: &str,
    motion: bool,
    recipe: Option<&Recipe>,
    previous: Option<&Journal>,
) -> Result<Vec<Plan>, String> {
    let opacity = recipe.map_or(Opacity::Original, |r| r.opacity);
    let edge = match recipe {
        Some(r) if r.resolved_backend() == ResolvedBackend::Polybar => r.edge,
        _ => Edge::Original,
    };
    let (polling, placed) = polling::plan(home, polling::Request::Full(action, edge))?;
    let mut plans = vec![picom::plan(home, action, motion, opacity)?, polling];
    let previous_bottom = previous.and_then(|j| j.recipe.as_ref()).is_some_and(|r| {
        r.edge == Edge::Bottom && r.resolved_backend() == ResolvedBackend::Polybar
    });
    if matches!(edge, Edge::Top | Edge::Bottom) || placed || previous_bottom {
        placement::check_colors(&home.read(TARGETS[2])?)?;
        plans.push(workspaces::plan_edge(home, edge, placed || previous_bottom)?);
    }
    Ok(plans)
}

// A legacy plain switch leaves independent layout/effect choices alone. Only
// unwind the additional axes owned by a preceding named recipe.
pub(super) fn clear_recipe_controls(
    home: &Home,
    previous: Option<&Journal>,
    restore: bool,
) -> Result<Vec<Plan>, String> {
    let mut plans = Vec::new();
    let recipe = previous.and_then(|journal| journal.recipe.as_ref());
    // The pending record carries the *prior* committed recipe. After an
    // interruption, the incoming overrides may already be on disk even when
    // the prior recipe had none. Reconcile exact known component bytes.
    let interrupted = restore && previous.is_some_and(|journal| journal.pending);
    let present = |backup| match fs::symlink_metadata(home.root.join(backup)) {
        Err(error) if error.kind() == ErrorKind::NotFound => false,
        _ => true,
    };
    if recipe.is_some_and(|recipe| recipe.opacity != Opacity::Original)
        || (interrupted && present(picom::BACKUP))
    {
        plans.extend(picom::clear_override(home)?);
    }
    let previous_bottom = recipe.is_some_and(|recipe| {
        recipe.edge == Edge::Bottom && recipe.resolved_backend() == ResolvedBackend::Polybar
    });
    if previous_bottom || (interrupted && present(polling::BACKUP)) {
        let (polling, bottom) = polling::plan(home, polling::Request::ClearEdge)?;
        if bottom || previous_bottom {
            placement::check_colors(&home.read(TARGETS[2])?)?;
            plans.push(polling);
            plans.push(workspaces::plan_edge(home, Edge::Original, true)?);
        }
    }
    Ok(plans)
}

// All baselines must be available before any live component is touched.
// They survive failures and full restore for independent recovery.

pub(super) fn apply(
    home: &Home,
    plans: &[Plan],
    next: impl FnOnce(&dyn Fn() -> Result<(), String>) -> Result<(), String>,
) -> Result<(), String> {
    for plan in plans {
        plan.save(home)?;
    }
    let verify = || plans.iter().try_for_each(|plan| plan.verify(home));
    let mut attempted = 0;
    let result = plans
        .iter()
        .try_for_each(|plan| {
            // Include the current file even when a post-rename sync fails.
            attempted += 1;
            home.install(plan.config, &plan.before, &plan.after)
        })
        .and_then(|_| verify())
        .and_then(|_| next(&verify));
    if let Err(mut error) = result {
        for plan in plans[..attempted].iter().rev() {
            if let Err(e) = home.install(plan.config, &plan.after, &plan.before) {
                error.push_str(&format!("; could not restore {}: {e}", plan.config));
            }
        }
        return Err(error);
    }
    Ok(())
}
