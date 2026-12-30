use super::*;
use std::os::unix::fs::symlink;

struct Fixture(Home);

impl Fixture {
    fn new(label: &str) -> Self {
        let root = env::temp_dir().join(format!("native-{label}-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
        for dir in [".vela", ".config/kitty", ".config/polybar", ".config/rofi/themes"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        fs::set_permissions(root.join(".vela"), fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(root.join(".config/rofi/config.rasi"), "@theme \"themes/nord.rasi\"").unwrap();
        fs::write(root.join(".config/kitty/kitty.conf"), "font_size 11\n").unwrap();
        fs::write(root.join(TARGETS[0]), "* {
    background: #010203;
    bg-alt: #123456;
    fg: #ffffff;
    accent-blue: #eeeeee;
    accent-crimson: #ffeeee;
}
window { width: 30%; }
").unwrap();
        fs::write(root.join(TARGETS[1]), "include kitty.conf
background #010203
foreground #ffffff
selection_background #ff5500
selection_foreground #eeeeee
cursor #eeeeee
cursor_text_color #111111
active_border_color #ff5500
inactive_border_color #123456
color1 #ff5500
map ctrl+shift+t new_tab
").unwrap();
        fs::write(
            root.join(TARGETS[2]),
            "[color]\r\nbg = #D0010203\r\nfg = #ffffff\r\nac = #ff5500\r\nred = #ff5500\r\n",
        ).unwrap();
        Self(Home::open(root).unwrap())
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0.root).unwrap();
    }
}

fn abyss() -> theme::Palette {
    theme::parse(include_str!("../../themes/abyss.theme")).unwrap()
}

#[test]
fn profile_rechecks_space_recovery_before_restore_not_plain_profile_preparation() {
    let fixture = Fixture::new("space-interlock");
    let home = &fixture.0;
    let state = home.root.join(SPACE_STATE);
    fs::write(&state, "pending\n").unwrap();
    for extra in [Full::Restore, Full::PlainRestore] {
        let result = prepare_switch(home, Some(extra));
        assert!(result.err().unwrap().contains("vela space exit"));
    }
    assert!(prepare_switch(home, None).is_ok());
    assert_eq!(fs::read_to_string(state).unwrap(), "pending\n");
    assert!(!home.root.join(BACKUP).exists());
}

#[test]
fn native_transition_is_selective_and_restores_the_first_snapshot() {
    let s = Fixture::new("original");
    let home = &s.0;
    let original = home.inspect().unwrap().0;
    home.change(Some(&abyss()), || {
        let (live, saved) = home.inspect()?;
        assert!(saved.is_some());
        assert!(live[0].contains("bg-alt: #86C9F5;"));
        assert!(live[0].contains("accent-blue: #091624;"));
        assert!(live[0].contains("window { width: 30%; }"));
        assert!(live[1].contains(&format!("color1 {}\nmap ctrl+shift+t new_tab", abyss().ansi_colors()[1])));
        assert!(live[1].contains("background #0A131E"));
        assert!(live[1].contains("selection_foreground #DDEBF7"));
        assert!(live[1].contains("cursor #5FD3C4"));
        assert!(live[2].contains("bg = #D0091624\r\n"));
        assert!(live[2].contains("red = #ff5500\r\n"));
        Ok(())
    }).unwrap();
    let first = home.inspect().unwrap().0;
    let predator = theme::parse(include_str!("../../themes/predator.theme")).unwrap();
    let failure = home.change(Some(&predator), || Err("downstream failed".into()));
    assert_eq!(failure.unwrap_err(), "downstream failed");
    assert_eq!(home.inspect().unwrap().0, first);
    home.change(Some(&predator), || Ok(())).unwrap();
    assert_ne!(home.inspect().unwrap().0, first);
    home.change(None, || Ok(())).unwrap();
    assert_eq!(home.inspect().unwrap().0, original);
    assert!(!home.root.join(BACKUP).exists());
}

#[test]
fn palette_only_journals_can_switch_profiles_and_restore_verbatim() {
    for wallpaper in [None, Some("abyss".to_owned())] {
        let s = Fixture::new("old-journal");
        let home = &s.0;
        let kitty = home.root.join(TARGETS[1]);
        let input = home.read(TARGETS[1]).unwrap().replace('\n', "\r\n");
        fs::write(&kitty, input + "repaint_delay 22\r\n# untouched\r\n").unwrap();
        let original = home.inspect().unwrap().0;
        home.change(Some(&abyss()), || Ok(())).unwrap();
        let mut old = home.inspect().unwrap().1.unwrap();
        old.wallpaper = wallpaper;
        assert!(old.after[1].ends_with("repaint_delay 22\r\n# untouched\r\n"));
        replace(&home.root.join(BACKUP), &old.encode(), 0o600).unwrap();
        home.change_with(Some(&abyss()), Some(("abyss", "zero")), |last, commit| {
            assert_eq!(last, old.wallpaper.as_deref());
            commit()
        })
        .unwrap();
        let managed = home.inspect().unwrap().0;
        assert!(managed[1].contains("# VELA original: repaint_delay 22\r\n# untouched\r\n"));
        assert!(managed[1].ends_with("cursor_blink_interval 0\r\nrepaint_delay 25\r\n"));
        home.change(None, || Ok(())).unwrap();
        assert_eq!(home.inspect().unwrap().0, original);
    }
}

#[test]
fn legacy_predator_bar_journal_restores_the_original_files() {
    let s = Fixture::new("legacy-predator");
    let home = &s.0;
    let bar = home.read(TARGETS[2]).unwrap()
        + "; keep this\r\nwhite=#AAAAAA\r\nblue = #0000FF\r\ngray = #D0888888";
    fs::write(home.root.join(TARGETS[2]), bar).unwrap();
    let original = home.inspect().unwrap().0;
    let predator = theme::parse(include_str!("../../themes/predator.theme")).unwrap();
    let mut legacy = colors::render(&original, &predator).unwrap();
    legacy[1] = colors::legacy_kitty_profile(&legacy[1], "pulse");
    // Use the previously shipped values, not the current style table.
    legacy[2] = "[color]\r\nbg = #D0391426\r\nfg = #FFF1E8\r\nac = #FFCE65\r\nred = #FF7A8B\r\n\
                 ; keep this\r\nwhite=#C6A4B6\r\nblue = #67F1D8\r\ngray = #D0DFBBBC".into();
    for (name, snapshot) in TARGETS.iter().zip(&legacy) {
        fs::write(home.root.join(name), snapshot).unwrap();
    }
    let journal = Journal {
        wallpaper: Some("predator".into()),
        recipe: None,
        pending: false,
        before: legacy.clone(),
        after: legacy,
        original: original.clone(),
    };
    replace(&home.root.join(BACKUP), &journal.encode(), 0o600).unwrap();

    home.change(None, || Ok(())).unwrap();
    assert_eq!(home.inspect().unwrap().0, original);
    assert!(!home.root.join(BACKUP).exists());
}

#[test]
fn atmosphere_reconstructs_tab_colors_and_refuses_unrelated_journal_bytes() {
    let s = Fixture::new("atmosphere-tabs");
    let home = &s.0;
    let path = home.root.join(TARGETS[1]);
    let original = home.read(TARGETS[1]).unwrap() + "active_tab_background #385068\r\n";
    fs::write(&path, &original).unwrap();
    let custom = theme::parse("background=#FFFFFF\nforeground=#EEEEEE\naccent=#CCCCCC\nborder=#222222\n").unwrap();
    home.change_with(Some(&custom), Some(("abyss", "pulse")), |_, commit| commit()).unwrap();
    let (files, journal) = home.inspect().unwrap();
    let valid = journal.unwrap();
    assert!(files[1].contains("# VELA original: active_tab_background #385068\r\n"));
    assert!(files[1].contains("active_tab_background #CCCCCC\r\n"));
    let mut edited = Journal::decode(&valid.encode()).unwrap();
    edited.before[1] = valid.before[1].replace("active_tab_background #CCCCCC", "active_tab_background #ABCDEF");
    edited.after[1] = edited.before[1].clone();
    fs::write(&path, &edited.after[1]).unwrap();
    replace(&home.root.join(BACKUP), &edited.encode(), 0o600).unwrap();
    assert!(home.inspect().err().unwrap().contains("outside managed settings"));
    fs::write(&path, &files[1]).unwrap();
    replace(&home.root.join(BACKUP), &valid.encode(), 0o600).unwrap();
    home.change(None, || Ok(())).unwrap();
    assert_eq!(home.read(TARGETS[1]).unwrap(), original);
}

#[test]
fn both_journal_snapshots_require_one_complete_generated_role_set() {
    let s = Fixture::new("bar-roles");
    let home = &s.0;
    let original_bar = home.read(TARGETS[2]).unwrap() + "blue = #112233\r\n";
    fs::write(home.root.join(TARGETS[2]), original_bar).unwrap();
    let original = home.inspect().unwrap().0;
    for style in &bar_style::STYLES {
        let mut journal = Journal {
            wallpaper: None,
            recipe: None,
            pending: false,
            before: original.clone(),
            after: original.clone(),
            original: original.clone(),
        };
        journal.after[2] = colors::primary(&original[2], style).unwrap();
        for _ in 0..2 {
            replace(&home.root.join(BACKUP), &journal.encode(), 0o600).unwrap();
            home.inspect().unwrap();
            let valid = journal.encode();
            let invalid = valid.replace(style.colors()[5].1, "#ABCDEF");
            assert_ne!(valid, invalid);
            replace(&home.root.join(BACKUP), &invalid, 0o600).unwrap();
            assert!(home.inspect().is_err());
            std::mem::swap(&mut journal.before, &mut journal.after);
        }
    }
}

#[test]
fn journal_validation_rejects_arbitrary_and_incomplete_policy_suffixes() {
    let s = Fixture::new("policy-mismatch");
    let home = &s.0;
    let original = home.inspect().unwrap().0;
    let mut journal = Journal {
        wallpaper: Some("abyss".to_owned()),
        recipe: None,
        pending: false,
        before: original.clone(),
        after: original.clone(),
        original,
    };
    for suffix in [
        "repaint_delay 25\n",
        "repaint_delay 16\nmap ctrl+f new_tab\n",
        "repaint_delay 16\nrepaint_delay 16\n",
        "# VELA original: repaint_delay 12\nrepaint_delay 16\n",
    ] {
        journal.after[1] = format!("{}{suffix}", journal.original[1]);
        replace(&home.root.join(BACKUP), &journal.encode(), 0o600).unwrap();
        for live in [&journal.before[1], &journal.after[1]] {
            fs::write(home.root.join(TARGETS[1]), live).unwrap();
            assert!(home.change(None, || Ok(())).is_err(), "{suffix:?}");
            assert_eq!(&home.read(TARGETS[1]).unwrap(), live);
        }
    }
}

#[test]
fn oversized_kitty_policy_is_refused_before_writing_a_journal() {
    let s = Fixture::new("policy-size");
    let home = &s.0;
    let mut original = home.read(TARGETS[1]).unwrap();
    original.push_str(&"#".repeat(CONFIG_LIMIT - original.len()));
    fs::write(home.root.join(TARGETS[1]), &original).unwrap();
    let result = home.change_with(Some(&abyss()), Some(("abyss", "zero")), |_, _| {
        panic!("must reject oversized file before callback")
    });
    assert!(result.unwrap_err().contains("size limit"));
    assert_eq!(home.read(TARGETS[1]).unwrap(), original);
    assert!(!home.root.join(BACKUP).exists());
}

#[test]
fn guards_manual_edits_symlinks_and_competing_writers() {
    let s = Fixture::new("guards");
    let home = &s.0;
    let apply = || home.change(Some(&abyss()), || Ok(()));
    fs::write(home.root.join(LOCK), "busy").unwrap();
    assert!(apply().is_err());
    fs::remove_file(home.root.join(LOCK)).unwrap();
    symlink(home.root.join(TARGETS[1]), home.root.join(BACKUP)).unwrap();
    assert!(apply().is_err());
    fs::remove_file(home.root.join(BACKUP)).unwrap();
    apply().unwrap();
    let target = home.root.join(TARGETS[1]);
    let manual = format!("{}# manual edit\n", fs::read_to_string(&target).unwrap());
    fs::write(&target, &manual).unwrap();
    assert!(apply().is_err());
    assert!(home.change(None, || Ok(())).is_err());
    assert_eq!(fs::read_to_string(&target).unwrap(), manual);
    fs::remove_file(&target).unwrap();
    symlink(home.root.join(TARGETS[0]), target).unwrap();
    assert!(home.inspect().is_err());
}

#[test]
fn rollback_preserves_a_concurrent_edit_but_reverts_other_files() {
    let s = Fixture::new("conflict");
    let home = &s.0;
    let original = home.inspect().unwrap().0;
    let result = home.change(Some(&abyss()), || {
        fs::write(home.root.join(TARGETS[1]), "user edit").unwrap();
        Err("downstream failure".into())
    });
    assert!(result.unwrap_err().contains("rollback incomplete"));
    assert_eq!(home.read(TARGETS[0]).unwrap(), original[0]);
    assert_eq!(home.read(TARGETS[1]).unwrap(), "user edit");
    assert_eq!(home.read(TARGETS[2]).unwrap(), original[2]);
    assert!(home.root.join(BACKUP).exists());
}

#[test]
fn interrupted_mixed_files_can_only_be_restored() {
    let s = Fixture::new("interrupted");
    let home = &s.0;
    let before = home.inspect().unwrap().0;
    let journal = Journal {
        wallpaper: None,
        recipe: None,
        pending: false,
        original: before.clone(),
        after: colors::render(&before, &abyss()).unwrap(),
        before,
    };
    replace(&home.root.join(BACKUP), &journal.encode(), 0o600).unwrap();
    fs::write(home.root.join(TARGETS[0]), &journal.after[0]).unwrap();
    assert!(home.change(Some(&abyss()), || Ok(())).is_err());
    home.change(None, || Ok(())).unwrap();
    assert_eq!(home.inspect().unwrap().0, journal.original);
}

#[test]
fn failure_after_journal_rename_recovers_complete_and_partial_rollbacks() {
    for obstruct in [false, true] {
        let s = Fixture::new("late");
        let home = &s.0;
        let original = home.inspect().unwrap().0;
        home.change_with(Some(&abyss()), Some(("abyss", "zero")), |_, commit| commit())
            .unwrap();
        let before = home.inspect().unwrap().0;
        let previous = home.read(BACKUP).unwrap();
        let predator = theme::parse(include_str!("../../themes/predator.theme")).unwrap();
        let obstacle = home
            .root
            .join(TARGETS[1])
            .with_extension(format!("vela-{}.tmp", std::process::id()));
        let failure = home.change_with(Some(&predator), Some(("predator", "pulse")), |last, commit| {
            assert_eq!(last, Some("abyss"));
            commit()?;
            // The committed bytes are visible, just as after a failed directory sync.
            let saved = home.inspect()?.1.unwrap();
            assert_eq!(saved.before, saved.after);
            assert_eq!(saved.wallpaper.as_deref(), Some("predator"));
            if obstruct {
                fs::write(&obstacle, "busy").unwrap();
            }
            Err("publication failed".into())
        });
        let error = failure.unwrap_err();
        assert!(error.contains("publication failed"));
        let (live, saved) = home.inspect().unwrap();
        let recovered = saved.unwrap();
        assert_eq!(recovered.wallpaper.as_deref(), Some("abyss"));
        assert_eq!(recovered.before, before);
        if obstruct {
            assert!(error.contains("backup retained"));
            assert_eq!(live[0], before[0]);
            assert_ne!(live[1], before[1]);
            assert_eq!(live[2], before[2]);
            assert!(home.change(Some(&abyss()), || Ok(())).is_err());
            fs::remove_file(obstacle).unwrap();
        } else {
            assert_eq!(live, before);
            assert_eq!(home.read(BACKUP).unwrap(), previous);
        }
        home.change(None, || Ok(())).unwrap();
        assert_eq!(home.inspect().unwrap().0, original);
    }
}

#[test]
fn failed_second_write_rolls_back_the_first() {
    let s = Fixture::new("partial");
    let home = &s.0;
    let original = home.inspect().unwrap().0;
    let temp = home.root.join(TARGETS[1]).with_extension(format!("vela-{}.tmp", std::process::id()));
    fs::write(&temp, "busy").unwrap();
    assert!(home.change(Some(&abyss()), || panic!("must not run")).is_err());
    assert_eq!(home.inspect().unwrap().0, original);
    assert_eq!(fs::read_to_string(temp).unwrap(), "busy");
}

#[test]
fn named_journal_distinguishes_metadata_only_pending_and_validates_wallpaper_tokens() {
    use crate::studio::recipe::Mode;

    let s = Fixture::new("recipe-journal");
    let home = &s.0;
    let before = home.inspect().unwrap().0;
    let mut recipe = Recipe::preset(Mode::Core, None);
    recipe.panel_items = "ram,time".parse().unwrap();
    let journal = Journal {
        wallpaper: Some(recipe.wallpaper.token().into()),
        recipe: Some(recipe.clone()),
        pending: true,
        original: before.clone(),
        before: before.clone(),
        after: before.clone(),
    };
    let encoded = journal.encode();
    let pending = Journal::decode(&encoded).unwrap();
    assert!(pending.interrupted());
    assert_eq!(pending.recipe.as_ref(), Some(&recipe));
    assert_eq!(pending.before, pending.after);
    let committed = Journal { pending: false, ..journal }.encode();
    assert!(!Journal::decode(&committed).unwrap().interrupted());
    assert!(Journal::decode(&committed.replacen("\0abyss\0", "\0/tmp/file\0", 1)).is_err());
    assert!(Journal::decode(&committed.replacen("\0abyss\0", "\0silence\0", 1)).is_err());

    fs::write(home.root.join(BACKUP), &encoded).unwrap();
    fs::set_permissions(home.root.join(BACKUP), fs::Permissions::from_mode(0o600)).unwrap();
    let refused = home.change(Some(&abyss()), || panic!("must not apply an interrupted journal"));
    assert!(refused.unwrap_err().contains("interrupted native write"));
    assert_eq!(home.read(BACKUP).unwrap(), encoded);
    home.change(None, || Ok(())).unwrap();
    assert_eq!(home.inspect().unwrap().0, before);
    assert!(!home.root.join(BACKUP).exists());
}

#[test]
fn native_journal_v3_decodes_v1_and_v2_recipes_and_placement_skips_vertical_or_hidden_edges() {
    use crate::studio::recipe::{BarBackend, Edge, Mode};

    let s = Fixture::new("recipe-v1v2");
    let home = &s.0;
    let before = home.inspect().unwrap().0;
    let v1_recipe = concat!(
        "VELA PROFILE 1\n",
        "mode=core\n",
        "theme=abyss\n",
        "wallpaper=abyss\n",
        "bar_palette=abyss\n",
        "bar_edge=bottom\n",
        "opacity=original\n",
        "motion=off\n",
        "panel_items=date,time,battery\n",
        "panel_size=regular\n",
        "panel_position=upper-center\n",
    );
    let legacy_backup = format!(
        "VELA NATIVE 3 committed\0abyss\0{v1_recipe}\0{}\0{}\0{}",
        before.join("\0"),
        before.join("\0"),
        before.join("\0"),
    );
    let decoded_v1 = Journal::decode(&legacy_backup).unwrap();
    let r1 = decoded_v1.recipe.as_ref().unwrap();
    assert_eq!(r1.edge, Edge::Bottom);
    assert_eq!(r1.bar_backend, BarBackend::Auto);

    let mut r2 = Recipe::preset(Mode::Core, None);
    r2.edge = Edge::Left;
    r2.bar_backend = BarBackend::Eww;
    let journal_v2 = Journal {
        wallpaper: Some(r2.wallpaper.token().into()),
        recipe: Some(r2.clone()),
        pending: false,
        original: before.clone(),
        before: before.clone(),
        after: before.clone(),
    };
    let decoded_v2 = Journal::decode(&journal_v2.encode()).unwrap();
    assert_eq!(decoded_v2.recipe.as_ref(), Some(&r2));

    let sample = "[bar/main]\nbottom = false\n";
    for edge in [Edge::Original, Edge::Left, Edge::Right, Edge::Hidden] {
        assert_eq!(
            placement::render(sample, placement::FileKind::Regular, edge).unwrap(),
            sample
        );
    }
}

#[test]
fn previous_release_kitty_policy_without_dynamic_opacity_still_restores_cleanly() {
    let s = Fixture::new("prev-kitty-compat");
    let home = &s.0;
    let original = home.inspect().unwrap().0;
    let forest = theme::parse(include_str!("../../themes/forest.theme")).unwrap();
    let mut prev = colors::render(&original, &forest).unwrap();
    prev[1] = colors::render_legacy_kitty(&original[1], &forest).unwrap();
    prev[1] = colors::previous_kitty_profile(&prev[1], "core", &forest);
    for (name, snapshot) in TARGETS.iter().zip(&prev) {
        fs::write(home.root.join(name), snapshot).unwrap();
    }
    let journal = Journal {
        wallpaper: Some("forest".into()),
        recipe: None,
        pending: false,
        before: prev.clone(),
        after: prev,
        original: original.clone(),
    };
    replace(&home.root.join(BACKUP), &journal.encode(), 0o600).unwrap();

    home.change(None, || Ok(())).unwrap();
    assert_eq!(home.inspect().unwrap().0, original);
    assert!(!home.root.join(BACKUP).exists());
}

#[test]
fn upgrade_from_b5e8a5e_kitty_palette_passes_drift_check_and_restores_byte_exact() {
    let s = Fixture::new("b5e8a5e-kitty-upgrade");
    let home = &s.0;
    let mut full_kitty = String::from(
        "include kitty.conf\n\
         background #091624\n\
         foreground #DAEBF9\n\
         selection_background #86C9F5\n\
         selection_foreground #091624\n\
         cursor #86C9F5\n\
         cursor_text_color #091624\n\
         active_border_color #86C9F5\n\
         inactive_border_color #365372\n",
    );
    for i in 0..16 {
        full_kitty.push_str(&format!("color{i} #{i:02x}{i:02x}{i:02x}\n"));
    }
    full_kitty.push_str("map ctrl+shift+t new_tab\n");
    fs::write(home.root.join(TARGETS[1]), &full_kitty).unwrap();
    let original = home.inspect().unwrap().0;
    let predator = theme::load(theme::bundled_dir(), "predator").unwrap();

    for theme_name in ["forest", "abyss", "predator", "silence"] {
        let old_palette = theme::load(theme::bundled_dir(), theme_name).unwrap();
        for mode in ["zero", "core", "pulse"] {
            let mut b5e8a5e = colors::render(&original, &old_palette).unwrap();
            b5e8a5e[1] = colors::render_legacy_kitty(&original[1], &old_palette).unwrap();
            b5e8a5e[1] = colors::v2_kitty_profile(&b5e8a5e[1], mode, &old_palette);
            for (name, snapshot) in TARGETS.iter().zip(&b5e8a5e) {
                fs::write(home.root.join(name), snapshot).unwrap();
            }
            let journal = Journal {
                wallpaper: Some(theme_name.into()),
                recipe: None,
                pending: false,
                before: b5e8a5e.clone(),
                after: b5e8a5e,
                original: original.clone(),
            };
            replace(&home.root.join(BACKUP), &journal.encode(), 0o600).unwrap();

            // Drift-check must accept the b5e8a5e journal without error.
            home.inspect().unwrap_or_else(|e| {
                panic!("b5e8a5e drift-check failed for {mode}/{theme_name}: {e}")
            });

            // Upgrading to a new Kitty theme must succeed cleanly.
            home.change_with(Some(&predator), Some(("predator", "pulse")), |_, commit| {
                commit()
            })
            .unwrap_or_else(|e| panic!("upgrade from {mode}/{theme_name} failed: {e}"));
            let upgraded = home.read(TARGETS[1]).unwrap();
            assert!(upgraded.contains("background #08090C\n"));
            assert!(upgraded.contains("tab_bar_style powerline\n"));

            // Restore returns byte-exact original Kitty config.
            home.change(None, || Ok(())).unwrap();
            assert_eq!(home.inspect().unwrap().0, original);
            assert!(!home.root.join(BACKUP).exists());
        }
    }
}

#[test]
fn kitty_rewrites_all_16_ansi_colors_per_theme_and_restores_byte_exact() {
    let s = Fixture::new("kitty-ansi16");
    let home = &s.0;
    let mut full_kitty = String::from(
        "include kitty.conf\n\
         background #101010\n\
         foreground #eeeeee\n\
         selection_background #222222\n\
         selection_foreground #eeeeee\n\
         cursor #cccccc\n\
         cursor_text_color #101010\n\
         active_border_color #aaaaaa\n\
         inactive_border_color #444444\n",
    );
    for i in 0..16 {
        full_kitty.push_str(&format!("color{i} #{i:02x}{i:02x}{i:02x}\n"));
    }
    full_kitty.push_str("map ctrl+shift+t new_tab\n");
    fs::write(home.root.join(TARGETS[1]), &full_kitty).unwrap();
    let original = home.inspect().unwrap().0;

    for name in [
        "forest", "abyss", "glacier", "predator", "silence", "nova", "trench", "nocturne", "lunar",
    ] {
        let palette = theme::load(theme::bundled_dir(), name).unwrap();
        let kt = palette.kitty_theme().expect("bundled KittyTheme");
        home.change_with(Some(&palette), Some((name, "pulse")), |_, commit| commit())
            .unwrap();
        let live = home.read(TARGETS[1]).unwrap();
        for (key, value) in [
            ("background", kt.background),
            ("foreground", kt.foreground),
            ("selection_background", kt.selection_background),
            ("selection_foreground", kt.selection_foreground),
            ("cursor", kt.cursor),
            ("cursor_text_color", kt.cursor_text_color),
            ("active_border_color", kt.active_border_color),
            ("inactive_border_color", kt.inactive_border_color),
            ("tab_bar_background", kt.tab_bar_background),
            ("active_tab_background", kt.active_tab_background),
            ("active_tab_foreground", kt.active_tab_foreground),
            ("inactive_tab_background", kt.inactive_tab_background),
            ("inactive_tab_foreground", kt.inactive_tab_foreground),
            ("cursor_shape", kt.cursor_shape),
            ("tab_bar_style", kt.tab_bar_style),
        ] {
            let line = format!("{key} {value}\n");
            assert!(live.contains(&line), "{name} missing {line:?} in:\n{live}");
        }
        for (idx, expected) in kt.ansi.iter().enumerate() {
            let line = format!("color{idx} {expected}\n");
            assert!(live.contains(&line), "{name} missing {line:?} in:\n{live}");
        }
        assert!(live.contains("map ctrl+shift+t new_tab\n"));
        assert!(live.contains("background_opacity 0.88\n"));
    }

    home.change(None, || Ok(())).unwrap();
    assert_eq!(home.inspect().unwrap().0, original);
    assert_eq!(home.read(TARGETS[1]).unwrap(), full_kitty);
    assert!(!home.root.join(BACKUP).exists());
}
