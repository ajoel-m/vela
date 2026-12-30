use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

pub fn native_files(home: &Path) {
    let state = home.join(".vela");
    fs::create_dir(&state).unwrap();
    fs::set_permissions(&state, fs::Permissions::from_mode(0o700)).unwrap();
    let config = home.join(".config");
    for path in ["rofi/themes", "kitty", "polybar"] {
        fs::create_dir_all(config.join(path)).unwrap();
    }
    let theme = config.join("rofi/themes/nord.rasi");
    let loader = config.join("rofi/config.rasi");
    let reference = format!("@theme \"{}\"", theme.display());
    fs::write(&loader, format!("//{reference}\n{reference}\n")).unwrap();
    let original = "* {\n background: #101010;\n bg-alt: #121212;\n fg: #FFFFFF;\n accent-blue: #111111;\n accent-crimson: #333333;\n}\n";
    fs::write(&theme, original).unwrap();
    fs::write(config.join("kitty/kitty.conf"), "font_size 11\n").unwrap();
    fs::write(
        config.join("kitty/bspwm.conf"),
        "include kitty.conf\nbackground #121212\nforeground #FFFFFF\nselection_background #333333\nselection_foreground #FFFFFF\ncursor #444444\ncursor_text_color #000000\nactive_border_color #ffffff\ninactive_border_color #EEEEEE\n",
    )
    .unwrap();
    fs::write(
        config.join("polybar/colors.ini"),
        "[color]\nbg = #E0101010\nfg = #ffffff\nac = #446688\n",
    )
    .unwrap();
    for path in [
        theme,
        loader,
        config.join("kitty/kitty.conf"),
        config.join("kitty/bspwm.conf"),
        config.join("polybar/colors.ini"),
    ] {
        fs::set_permissions(path, fs::Permissions::from_mode(0o664)).unwrap();
    }
}
