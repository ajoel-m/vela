mod colors;
mod full;
pub(crate) mod picom;
mod placement;
pub(crate) mod polling;
pub(crate) mod workspaces;

use crate::studio::{
    art::Wallpaper,
    recipe::{Motion, Recipe},
};
use crate::{bar_style, state, theme};
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

type Files = [String; 3];
const TARGETS: [&str; 3] = [
    ".config/rofi/themes/nord.rasi",
    ".config/kitty/bspwm.conf",
    ".config/polybar/colors.ini",
];
const BACKUP: &str = ".vela/native.backup";
const LOCK: &str = ".vela/native.lock";
pub(crate) const FULLSCREEN_STATE: &str = ".vela/bar-fullscreen.state";
const SPACE_STATE: &str = ".vela/bar-space.state";
const CONFIG_LIMIT: usize = 1_000_000;

struct Home {
    root: PathBuf,
    uid: u32,
}

struct Journal {
    wallpaper: Option<String>,
    recipe: Option<Recipe>,
    pending: bool,
    original: Files,
    before: Files,
    after: Files,
}

impl Journal {
    fn encode(&self) -> String {
        let header = if self.pending || self.recipe.is_some() {
            let phase = if self.pending { "pending" } else { "committed" };
            let token = self.wallpaper.as_deref().unwrap_or_default();
            let recipe = self.recipe.as_ref().map(Recipe::encode).unwrap_or_default();
            format!("VELA NATIVE 3 {phase}\0{token}\0{recipe}")
        } else {
            match &self.wallpaper {
                Some(name) => format!("VELA NATIVE 2 {name}"),
                None => "VELA NATIVE 1".into(),
            }
        };
        format!(
            "{header}\0{}\0{}\0{}",
            self.original.join("\0"),
            self.before.join("\0"),
            self.after.join("\0")
        )
    }

    fn decode(data: &str) -> Result<Self, String> {
        let fields: Vec<_> = data.splitn(13, '\0').collect();
        let (wallpaper, recipe, pending, files) = match fields.as_slice() {
            ["VELA NATIVE 1", files @ ..] if files.len() == 9 => (None, None, false, files),
            [header, files @ ..] if files.len() == 9 => {
                let name = header
                    .strip_prefix("VELA NATIVE 2 ")
                    .ok_or("invalid native backup")?;
                if !crate::wallpaper::BUNDLED.contains(&name) {
                    return Err("invalid native backup wallpaper".into());
                }
                (Some(name.to_owned()), None, false, files)
            }
            [header @ ("VELA NATIVE 3 pending" | "VELA NATIVE 3 committed"), token, recipe, files @ ..]
                if files.len() == 9 =>
            {
                let pending = *header == "VELA NATIVE 3 pending";
                let wallpaper = if token.is_empty() {
                    None
                } else {
                    token
                        .parse::<Wallpaper>()
                        .map_err(|_| "invalid native backup wallpaper")?;
                    Some((*token).to_owned())
                };
                let recipe = if recipe.is_empty() {
                    None
                } else {
                    let recipe =
                        Recipe::decode(recipe).map_err(|_| "invalid native backup recipe")?;
                    if wallpaper.as_deref() != Some(recipe.wallpaper.token()) {
                        return Err("native backup recipe and wallpaper disagree".into());
                    }
                    Some(recipe)
                };
                if !pending && (recipe.is_none() || files[3..6] != files[6..9]) {
                    return Err("invalid committed native backup".into());
                }
                (wallpaper, recipe, pending, files)
            }
            _ => return Err("invalid native backup".into()),
        };
        let group = |start: usize| std::array::from_fn(|i| files[start + i].to_owned());
        Ok(Self {
            wallpaper,
            recipe,
            pending,
            original: group(0),
            before: group(3),
            after: group(6),
        })
    }

    fn interrupted(&self) -> bool {
        // Older versions signal interruption by differing file snapshots.
        self.pending || self.before != self.after
    }
}

impl Home {
    fn open(root: PathBuf) -> Result<Self, String> {
        if !root.is_absolute() {
            return Err("native settings require an absolute HOME".into());
        }
        let private = root.join(".vela");
        state::validate_dir(&private)?;
        let uid = fs::metadata(&root).map_err(|e| e.to_string())?.uid();
        let meta = fs::metadata(&private).map_err(|e| e.to_string())?;
        if meta.uid() != uid || meta.mode() & 0o777 != 0o700 {
            return Err("expected a private ~/.vela directory (mode 700)".into());
        }
        Ok(Self { root, uid })
    }

    fn read(&self, name: &str) -> Result<String, String> {
        let path = self.root.join(name);
        state::validate_dir(path.parent().unwrap())?;
        let meta = fs::symlink_metadata(&path).map_err(|e| format!("{name}: {e}"))?;
        let private = matches!(name, BACKUP | polling::BACKUP | picom::BACKUP | workspaces::BACKUP | FULLSCREEN_STATE | SPACE_STATE);
        let limit = match name {
            BACKUP => 10_000_000,
            polling::BACKUP => (CONFIG_LIMIT + polling::HEADER.len()) as u64,
            picom::BACKUP => (CONFIG_LIMIT + picom::HEADER.len()) as u64,
            workspaces::BACKUP => (CONFIG_LIMIT + workspaces::HEADER.len()) as u64,
            FULLSCREEN_STATE => 512,
            SPACE_STATE => 2048,
            _ => CONFIG_LIMIT as u64,
        };
        if !meta.is_file()
            || meta.nlink() != 1
            || meta.uid() != self.uid
            || meta.mode() & 0o7113 != 0
            || meta.mode() & 0o600 != 0o600
            || (private && meta.mode() & 0o077 != 0)
            || meta.len() > limit
        {
            return Err(format!("unsafe or unsupported file: {name}"));
        }
        let text = fs::read_to_string(path).map_err(|e| format!("{name}: {e}"))?;
        if name != BACKUP && text.contains('\0') {
            return Err(format!("invalid configuration: {name}"));
        }
        Ok(text)
    }

    fn saved_journal(&self) -> Result<Option<Journal>, String> {
        match fs::symlink_metadata(self.root.join(BACKUP)) {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
            Ok(_) => Journal::decode(&self.read(BACKUP)?).map(Some),
        }
    }

    fn inspect(&self) -> Result<(Files, Option<Journal>), String> {
        let loader = self.read(".config/rofi/config.rasi")?;
        let mut active = loader
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with("//"));
        let expected = format!("@theme \"{}\"", self.root.join(TARGETS[0]).display());
        let directive = active.next().unwrap_or_default();
        if active.next().is_some()
            || !(directive == expected
                || directive == "@theme \"themes/nord.rasi\""
                || directive == "@theme \"~/.config/rofi/themes/nord.rasi\"")
        {
            return Err("Rofi must load the expected themes/nord.rasi".into());
        }
        self.read(".config/kitty/kitty.conf")?;
        let files = [
            self.read(TARGETS[0])?,
            self.read(TARGETS[1])?,
            self.read(TARGETS[2])?,
        ];
        let neutral = theme::parse(include_str!("../themes/abyss.theme"))?;
        let Some(journal) = self.saved_journal()? else {
            colors::render(&files, &neutral)?;
            return Ok((files, None));
        };
        for (i, live) in files.iter().enumerate() {
            if live != &journal.before[i] && live != &journal.after[i] {
                return Err(format!("manual edit detected: {}", TARGETS[i]));
            }
        }
        // Check both sides of an interrupted transition. Normalize primary colors only;
        // never strip a suffix or trust comments as evidence of a managed block.
        let base = colors::render(&journal.original, &neutral)?;
        for snapshot in [&journal.before, &journal.after] {
            let normalized = colors::render(snapshot, &neutral)?;
            if normalized[0] != base[0]
                || !colors::managed_bar(&base[2], &normalized[2])
                || !colors::managed_kitty(&base[1], &normalized[1], &snapshot[1])
            {
                return Err("native backup differs outside managed settings".into());
            }
        }
        Ok((files, Some(journal)))
    }

    fn locked(&self, action: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        let lock = self.root.join(LOCK);
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&lock)
            .map_err(|e| format!("cannot acquire {LOCK}: {e}"))?;
        let result = action();
        match (result, fs::remove_file(lock)) {
            (result, Ok(())) => result,
            (Ok(()), Err(e)) => Err(format!("operation completed but cannot release {LOCK}: {e}")),
            (Err(error), Err(e)) => Err(format!("{error}; cannot release {LOCK}: {e}")),
        }
    }

    fn install(&self, name: &str, before: &str, after: &str) -> Result<(), String> {
        let current = self.read(name)?;
        if current == after {
            return Ok(());
        }
        if current != before {
            return Err(format!("manual edit detected: {name}"));
        }
        let path = self.root.join(name);
        let mode = fs::symlink_metadata(&path).map_err(|e| e.to_string())?.mode() & 0o777;
        replace(&path, after, mode)
    }

    fn change(
        &self,
        palette: Option<&theme::Palette>,
        next: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        self.change_with(palette, None, |_, commit| {
            next()?;
            commit()
        })
    }

    fn change_with(
        &self,
        palette: Option<&theme::Palette>,
        preset: Option<(&str, &str)>,
        next: impl FnOnce(Option<&str>, &dyn Fn() -> Result<(), String>) -> Result<(), String>,
    ) -> Result<(), String> {
        self.locked(|| self.change_unlocked(palette, preset, None, None, next))
    }

    fn change_unlocked(
        &self,
        palette: Option<&theme::Palette>,
        preset: Option<(&str, &str)>,
        style: Option<&bar_style::Style>,
        recipe: Option<&Recipe>,
        next: impl FnOnce(Option<&str>, &dyn Fn() -> Result<(), String>) -> Result<(), String>,
    ) -> Result<(), String> {
        if palette.is_none() && space_pending(&self.root)? {
            return Err("full workspace recovery is pending; run `vela space exit` before restoring the desktop".into());
        }
        let (before, saved) = self.inspect()?;
        let original = match &saved {
            Some(j) if palette.is_some() && j.interrupted() => {
                return Err("interrupted native write; run native restore".into());
            }
            Some(j) => j.original.clone(),
            None if palette.is_none() => return Err("no native backup to restore".into()),
            None => before.clone(),
        };
        let after = target_files(&original, &before, palette, preset, style)?;
        let journal = Journal {
            wallpaper: saved.as_ref().and_then(|j| j.wallpaper.clone()),
            recipe: saved.as_ref().and_then(|j| j.recipe.clone()),
            pending: true,
            original,
            before,
            after,
        };
        let backup = self.root.join(BACKUP);
        let pending = journal.encode();
        replace(&backup, &pending, 0o600)?;
        let committed = palette.map(|_| {
            Journal {
                wallpaper: preset.map(|(name, _)| name.to_owned()),
                recipe: recipe.cloned(),
                pending: false,
                original: journal.original.clone(),
                before: journal.after.clone(),
                after: journal.after.clone(),
            }
            .encode()
        });
        let commit = || {
            for (name, expected) in TARGETS.iter().zip(&journal.after) {
                if self.read(name)? != *expected {
                    return Err(format!("manual edit detected: {name}"));
                }
            }
            if self.read(BACKUP)? != pending {
                return Err("native journal changed during switch".into());
            }
            match &committed {
                Some(data) => replace(&backup, data, 0o600)
                    .map_err(|e| format!("cannot commit native journal: {e}")),
                None => fs::remove_file(&backup)
                    .map_err(|e| format!("cannot remove native journal: {e}")),
            }
        };
        let result = TARGETS
            .iter()
            .enumerate()
            .try_for_each(|(i, name)| self.install(name, &journal.before[i], &journal.after[i]))
            .and_then(|_| next(journal.wallpaper.as_deref(), &commit));
        if let Err(error) = result {
            return Err(match self.rollback(&journal, saved.as_ref(), committed.as_deref()) {
                Ok(()) => error,
                Err(e) => format!("{error}; native rollback incomplete: {e}"),
            });
        }
        Ok(())
    }

    fn rollback(
        &self,
        journal: &Journal,
        saved: Option<&Journal>,
        committed: Option<&str>,
    ) -> Result<(), String> {
        let backup = self.root.join(BACKUP);
        // Never remove or reuse the temporary file that may have blocked commit.
        let recover = |data: &str| replace_using(&backup, data, 0o600, "vela-rollback");
        let pending = journal.encode();
        let current = self.read(BACKUP)?;
        if current != pending {
            if Some(current.as_str()) != committed {
                return Err("native journal changed; inspect backup before retrying".into());
            }
            // A rename may have succeeded even if directory sync failed. Restore
            // coverage for both versions before reverting any individual file.
            if let Err(e) = recover(&pending) {
                if self.read(BACKUP)? != pending {
                    return Err(format!("cannot reopen native journal: {e}; backup retained"));
                }
            }
        }
        let mut failures = Vec::new();
        for (i, name) in TARGETS.iter().enumerate().rev() {
            if let Err(e) = self.install(name, &journal.after[i], &journal.before[i]) {
                failures.push(e);
            }
        }
        if !failures.is_empty() {
            return Err(format!("{}; backup retained", failures.join("; ")));
        }
        match saved {
            Some(old) => recover(&old.encode()),
            None => fs::remove_file(backup).map_err(|e| e.to_string()),
        }
        .map_err(|e| format!("cannot restore previous native journal: {e}"))
    }
}

fn target_files(
    original: &Files,
    before: &Files,
    palette: Option<&theme::Palette>,
    preset: Option<(&str, &str)>,
    style: Option<&bar_style::Style>,
) -> Result<Files, String> {
    let after = match (palette, preset) {
        (Some(p), Some((_, mode))) => {
            // Kitty policies always start from the original. Plain switches
            // leave the optional bar roles from the last full switch alone.
            let mut files = colors::render_with_bar(original, p, &before[2], style)?;
            files[1] = colors::kitty_profile(&files[1], mode, p);
            files
        }
        (Some(p), None) => colors::render(before, p)?,
        (None, _) => original.clone(),
    };
    if after.iter().any(|file| file.len() > CONFIG_LIMIT) {
        return Err("native result exceeds the configuration size limit".into());
    }
    Ok(after)
}

fn replace(path: &Path, text: &str, mode: u32) -> Result<(), String> {
    replace_using(path, text, mode, "vela")
}

fn replace_using(path: &Path, text: &str, mode: u32, prefix: &str) -> Result<(), String> {
    let tmp = path.with_extension(format!("{prefix}-{}.tmp", std::process::id()));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(|e| format!("{tmp:?}: {e}"))?;
    let result = file
        .write_all(text.as_bytes())
        .and_then(|_| file.set_permissions(fs::Permissions::from_mode(mode)))
        .and_then(|_| file.sync_all())
        .and_then(|_| fs::rename(&tmp, path))
        .and_then(|_| File::open(path.parent().unwrap())?.sync_all());
    if let Err(e) = result {
        let _ = fs::remove_file(tmp);
        return Err(format!("cannot write {path:?}: {e}"));
    }
    Ok(())
}

fn home() -> Result<Home, String> {
    Home::open(env::var_os("HOME").ok_or("missing HOME")?.into())
}

pub(crate) struct BarState<'a>(&'a Home);

impl BarState<'_> {
    pub(crate) fn root(&self) -> &Path {
        &self.0.root
    }

    pub(crate) fn locked(&self, action: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        self.0.locked(action)
    }

    pub(crate) fn lock_present(&self) -> Result<bool, String> {
        match fs::symlink_metadata(self.root().join(LOCK)) {
            Ok(_) => Ok(true),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
            Err(error) => Err(format!("cannot inspect native desktop lock: {error}")),
        }
    }

    pub(crate) fn committed_bar_edge(&self) -> Option<crate::studio::recipe::Edge> {
        let journal = self.0.saved_journal().ok().flatten()?;
        if journal.interrupted() { return None; }
        journal.recipe.map(|recipe| recipe.edge)
    }

    fn read_state(&self, name: &str) -> Result<Option<String>, String> {
        match fs::symlink_metadata(self.root().join(name)) {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            _ => self.0.read(name).map(Some),
        }
    }

    fn write_state(&self, name: &str, state: Option<&str>) -> Result<(), String> {
        let path = self.root().join(name);
        match state {
            Some(data) => replace(&path, data, 0o600),
            None => fs::remove_file(&path)
                .and_then(|_| File::open(path.parent().unwrap())?.sync_all())
                .map_err(|e| format!("cannot remove fullscreen recovery state: {e}")),
        }
    }

    pub(crate) fn read_fullscreen(&self) -> Result<Option<String>, String> {
        self.read_state(FULLSCREEN_STATE)
    }

    pub(crate) fn write_fullscreen(&self, value: Option<&str>) -> Result<(), String> {
        self.write_state(FULLSCREEN_STATE, value)
    }

    pub(crate) fn read_space(&self) -> Result<Option<String>, String> {
        self.read_state(SPACE_STATE)
    }

    pub(crate) fn write_space(&self, value: Option<&str>) -> Result<(), String> {
        self.write_state(SPACE_STATE, value)
    }
}

pub(crate) fn with_bar_state(
    action: impl FnOnce(BarState<'_>) -> Result<(), String>,
) -> Result<(), String> {
    let home = home()?;
    action(BarState(&home))
}

pub(crate) fn with_bar_state_at(
    root: &Path,
    action: impl FnOnce(BarState<'_>) -> Result<(), String>,
) -> Result<(), String> {
    let home = Home::open(root.to_owned())?;
    action(BarState(&home))
}

pub(crate) fn space_pending(home: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(home.join(SPACE_STATE)) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("cannot inspect full workspace recovery: {e}")),
    }
}

pub(crate) fn with_bar_lock_if_present(root: &Path, action: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    match fs::symlink_metadata(root.join(".vela")) {
        Err(e) if e.kind() == ErrorKind::NotFound => action(),
        _ => Home::open(root.to_owned())?.locked(action),
    }
}

pub fn preflight(restore: bool) -> Result<PathBuf, String> {
    Ok(preflight_home(restore)?.root)
}

fn preflight_home(restore: bool) -> Result<Home, String> {
    let home = home()?;
    match fs::symlink_metadata(home.root.join(LOCK)) {
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        _ => return Err("native lock present or inaccessible".into()),
    }
    let (_, saved) = home.inspect()?;
    if restore && saved.is_none() {
        return Err("no native backup to restore".into());
    }
    if !restore && saved.is_some_and(|j| j.interrupted()) {
        return Err("interrupted native write; run native restore".into());
    }
    Ok(home)
}

pub(crate) struct Switch<'a> {
    home: &'a Home,
    components: Vec<full::Plan>,
    style: Option<&'static bar_style::Style>,
}

pub(crate) enum Full<'a> {
    Apply(&'a str, &'a str, bool),
    Recipe(&'a Recipe, &'a theme::Palette),
    Restore,
    PlainRestore,
}

pub fn inspect_full_switch(mode: &str, theme: &str, motion: bool) -> Result<PathBuf, String> {
    let home = preflight_home(false)?;
    prepare_switch(&home, Some(Full::Apply(mode, theme, motion)))?;
    Ok(home.root)
}

pub(crate) fn inspect_recipe_switch(
    recipe: &Recipe,
    palette: &theme::Palette,
) -> Result<PathBuf, String> {
    let home = preflight_home(false)?;
    prepare_switch(&home, Some(Full::Recipe(recipe, palette)))?;
    Ok(home.root)
}

fn prepare_switch<'a>(home: &'a Home, extra: Option<Full<'_>>) -> Result<Switch<'a>, String> {
    if matches!(extra, Some(Full::Restore | Full::PlainRestore)) && space_pending(&home.root)? {
        return Err("full workspace recovery is pending; run `vela space exit` before restoring the desktop".into());
    }
    let (components, style) = match extra {
        None | Some(Full::PlainRestore) => {
            let saved = home.saved_journal()?;
            let restore = matches!(extra, Some(Full::PlainRestore));
            if !restore && saved.as_ref().is_some_and(Journal::interrupted) {
                return Err("interrupted native write; restore before switching again".into());
            }
            (full::clear_recipe_controls(home, saved.as_ref(), restore)?, None)
        }
        Some(Full::Restore) => {
            let saved = home.saved_journal()?;
            (full::plan(home, "restore", false, None, saved.as_ref())?, None)
        }
        Some(Full::Apply(mode, bar_palette, motion)) => {
            let style = bar_style::lookup(mode, bar_palette)?;
            colors::primary(&home.read(TARGETS[2])?, style)
                .map_err(|e| format!("Polybar: {e}"))?;
            let saved = home.saved_journal()?;
            (full::plan(home, mode, motion, None, saved.as_ref())?, Some(style))
        }
        Some(Full::Recipe(recipe, palette)) => {
            recipe.validate()?;
            let (before, saved) = home.inspect()?;
            if saved.as_ref().is_some_and(Journal::interrupted) {
                return Err("interrupted native write; restore before switching again".into());
            }
            if let Some(previous) = saved.as_ref().and_then(|j| j.wallpaper.as_deref()) {
                if previous.starts_with("local-") {
                    Wallpaper::resolve_token(&home.root, previous)
                        .map_err(|e| format!("last switch wallpaper cannot be recovered: {e}"))?;
                }
            }
            let original = saved.as_ref().map_or(&before, |j| &j.original);
            let mode = recipe.mode.as_str();
            let style = bar_style::lookup(mode, recipe.bar_palette.as_str())?;
            target_files(
                original,
                &before,
                Some(palette),
                Some((recipe.wallpaper.token(), mode)),
                Some(style),
            )?;
            let motion = recipe.motion == Motion::On;
            (full::plan(home, mode, motion, Some(recipe), saved.as_ref())?, Some(style))
        }
    };
    Ok(Switch { home, components, style })
}

// Release the native lock outside the bspwm rollback boundary: a cleanup
// error after selection publication must not revert only the geometry.
pub(crate) fn with_switch_lock(
    extra: Option<Full<'_>>,
    action: impl FnOnce(Switch<'_>) -> Result<(), String>,
) -> Result<(), String> {
    let home = home()?;
    home.locked(|| {
        // Preflight before any bspwm change. The plans recheck their snapshots
        // after the geometry update and before installing any component.
        action(prepare_switch(&home, extra)?)
    })
}

impl Switch<'_> {
    /// Commit after setting the wallpaper and before publishing selection.
    pub(crate) fn apply(
        self,
        preset: Option<(&theme::Palette, &str, &str)>,
        next: impl FnOnce(Option<&str>, &dyn Fn() -> Result<(), String>) -> Result<(), String>,
    ) -> Result<(), String> {
        self.apply_with(preset, None, next)
    }

    pub(crate) fn apply_recipe(
        self,
        palette: &theme::Palette,
        recipe: &Recipe,
        next: impl FnOnce(Option<&str>, &dyn Fn() -> Result<(), String>) -> Result<(), String>,
    ) -> Result<(), String> {
        let preset = (palette, recipe.wallpaper.token(), recipe.mode.as_str());
        self.apply_with(Some(preset), Some(recipe), next)
    }

    fn apply_with(
        self,
        preset: Option<(&theme::Palette, &str, &str)>,
        recipe: Option<&Recipe>,
        next: impl FnOnce(Option<&str>, &dyn Fn() -> Result<(), String>) -> Result<(), String>,
    ) -> Result<(), String> {
        let (palette, settings) = preset.map(|(p, name, mode)| (p, (name, mode))).unzip();
        self.home.change_unlocked(palette, settings, self.style, recipe, |previous, commit| {
            if self.components.is_empty() {
                return next(previous, commit);
            }
            full::apply(self.home, &self.components, |verify| {
                next(previous, &|| {
                    verify()?;
                    commit()?;
                    if preset.is_some() {
                        verify()?;
                    }
                    Ok(())
                })
            })
        })
    }
}

/// Historical record only: never infer current X11 state or reload a profile.
pub(crate) fn last_committed_recipe() -> Result<Option<Recipe>, String> {
    let Some(root) = env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    else {
        return Ok(None);
    };
    match fs::symlink_metadata(root.join(BACKUP)) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot inspect native backup: {e}")),
        Ok(_) => {}
    }
    let home = Home::open(root)?;
    let journal = Journal::decode(&home.read(BACKUP)?)?;
    match fs::symlink_metadata(home.root.join(LOCK)) {
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        _ => return Err("native switch in progress or interrupted; inspect the native lock".into()),
    }
    if journal.interrupted() {
        return Err("interrupted native write; restore before using the applied profile".into());
    }
    Ok(journal.recipe)
}

pub fn run(action: &str) -> Result<(), String> {
    match action {
        "check" => {
            preflight(false)?;
            println!("Rofi, Kitty and Polybar palette files: compatible");
        }
        "restore" => {
            home()?.change(None, || Ok(()))?;
            crate::kitty::reload_live_kitty();
            println!("Restored original Rofi, Kitty and Polybar settings.");
        }
        _ => return Err(crate::USAGE.into()),
    }
    Ok(())
}

#[cfg(test)]
mod tests;
