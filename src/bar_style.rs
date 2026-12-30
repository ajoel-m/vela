use crate::apps::readable;

// These names are the existing [color] contract, not literal hues. Keep
// previously shipped role sets available for native journal recovery.
pub(crate) struct Style {
    mode: &'static str,
    theme: &'static str,
    rgb: [&'static str; 7],
}

const fn style(mode: &'static str, theme: &'static str, rgb: [&'static str; 7]) -> Style {
    Style { mode, theme, rgb }
}

pub(crate) const STYLES: [Style; 27] = [
    // Surface, primary text, urgent, empty, focused, occupied, secondary.
    style("zero", "abyss", [
        "#0E141B", "#E3E8EE", "#F2CC84", "#9EAAB8", "#C1E5FF", "#81B3D7", "#A9B8C5",
    ]),
    style("zero", "forest", [
        "#0B0E14", "#F0F2F5", "#E4C38F", "#9AA7B8", "#FF7A90", "#81B9D0", "#9CC6A8",
    ]),
    style("zero", "glacier", [
        "#0A1226", "#E2ECFA", "#F0C67F", "#7B98C2", "#74B8F7", "#94D0FF", "#B4C9E4",
    ]),
    style("zero", "lunar", [
        "#0B0910", "#EAE4F2", "#D9C3A3", "#7B7091", "#A984DB", "#84A6E3", "#B8AEC9",
    ]),
    style("zero", "nocturne", [
        "#0B090B", "#EFE6DC", "#E8D7A8", "#8A797E", "#E55A65", "#8899C9", "#C2B5B8",
    ]),
    style("zero", "nova", [
        "#080608", "#F4ECE6", "#F2C166", "#9A848B", "#F04A5B", "#73A8E6", "#C8B8BE",
    ]),
    style("zero", "predator", [
        "#171315", "#ECE6E4", "#EAC081", "#ABA3A6", "#FFA2AC", "#ADA4CF", "#BCAFB1",
    ]),
    style("zero", "silence", [
        "#0B0B0D", "#E8E8EB", "#E7C79A", "#95969D", "#F1B1BC", "#ABBBD3", "#B0B0B6",
    ]),
    style("zero", "trench", [
        "#071113", "#DCECEB", "#DFC078", "#6A9194", "#5FB8AD", "#6CA2D6", "#A4C2C4",
    ]),
    style("core", "abyss", [
        "#091624", "#DAEBF9", "#FFBE78", "#92A8BD", "#86C9F5", "#79D3B4", "#AAC1D6",
    ]),
    style("core", "forest", [
        "#0D1017", "#F0F2F5", "#E4C38F", "#9AA7B8", "#FF6B85", "#81B9D0", "#B0C2D4",
    ]),
    style("core", "glacier", [
        "#0A1226", "#E2ECFA", "#F0C67F", "#7B98C2", "#C19AF5", "#94D0FF", "#B4C9E4",
    ]),
    style("core", "lunar", [
        "#0B0910", "#EAE4F2", "#D9C3A3", "#7B7091", "#C4A6F0", "#84A6E3", "#B8AEC9",
    ]),
    style("core", "nocturne", [
        "#0B090B", "#EFE6DC", "#E8D7A8", "#8A797E", "#D64550", "#8899C9", "#C2B5B8",
    ]),
    style("core", "nova", [
        "#080608", "#F4ECE6", "#F2C166", "#9A848B", "#E63244", "#6AC6D9", "#C8B8BE",
    ]),
    style("core", "predator", [
        "#100B0F", "#FBEBDB", "#FFC06D", "#AD9BA6", "#FF6976", "#8DBADB", "#C3ABA7",
    ]),
    style("core", "silence", [
        "#040405", "#E7E7E9", "#F1CA86", "#9E9EA8", "#FA6876", "#A4AACF", "#BEBEC5",
    ]),
    style("core", "trench", [
        "#071113", "#DCECEB", "#DFC078", "#6A9194", "#5FB8AD", "#6ED2CC", "#A4C2C4",
    ]),
    style("pulse", "abyss", [
        "#122C46", "#EFFAFF", "#FFAD87", "#A0BCD4", "#72D9FF", "#74F5C4", "#BDCEE1",
    ]),
    style("pulse", "forest", [
        "#131A26", "#F7F9FC", "#FFD08A", "#A8B8CC", "#FF7B93", "#8ED0E8", "#C4D4E4",
    ]),
    style("pulse", "glacier", [
        "#101D3B", "#F0F6FF", "#FFDA9C", "#8EAAD4", "#D6B8FF", "#9BE9F5", "#C8DAF2",
    ]),
    style("pulse", "lunar", [
        "#151021", "#F5F2FA", "#EDE0C7", "#9588B0", "#C4A6F0", "#96E0EB", "#D0C6E0",
    ]),
    style("pulse", "nocturne", [
        "#171114", "#F8F2EC", "#F7E9C4", "#A39196", "#F77E88", "#9EDBDB", "#D6C8CC",
    ]),
    style("pulse", "nova", [
        "#140D11", "#FAF4F0", "#FFD68A", "#B59BA2", "#FF6E7D", "#8EE0F0", "#DDD0D4",
    ]),
    style("pulse", "predator", [
        "#0D0D10", "#FFF1E8", "#FFCE65", "#C6A4B6", "#FF7A8B", "#67F1D8", "#DFBBBC",
    ]),
    style("pulse", "silence", [
        "#261321", "#FAF2FD", "#FFC985", "#B19EB3", "#FF8098", "#9AC9FF", "#D4C2D8",
    ]),
    style("pulse", "trench", [
        "#0D2024", "#EEF8F7", "#F2D799", "#82A8AC", "#82D9CE", "#92EBE5", "#BDD8DA",
    ]),
];

pub(crate) fn lookup(mode: &str, theme: &str) -> Result<&'static Style, String> {
    STYLES
        .iter()
        .find(|s| s.mode == mode && s.theme == theme)
        .ok_or_else(|| "expected a bundled bar mode and theme".into())
}

impl Style {
    pub(crate) fn colors(&self) -> [(&'static str, &'static str); 7] {
        let [bg, fg, urgent, empty, focused, occupied, secondary] = self.rgb;
        [
            ("bg", bg),
            ("fg", readable(bg, fg)),
            ("ac", readable(bg, urgent)),
            ("white", readable(bg, empty)),
            ("red", readable("#000000", readable(bg, focused))),
            ("blue", readable(bg, occupied)),
            ("gray", readable(bg, secondary)),
        ]
    }
}
