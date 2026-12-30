use crate::model::SeedColor;
use gpui_kit::{Hsla, rgb};

/// Google Material Design 3 (M3) 语义色彩令牌
#[allow(dead_code)]
#[derive(Clone, Copy, Debug)]
pub struct M3Palette {
    pub is_dark: bool,
    pub primary: Hsla,
    pub on_primary: Hsla,
    pub primary_container: Hsla,
    pub on_primary_container: Hsla,

    pub secondary_container: Hsla,
    pub on_secondary_container: Hsla,

    pub surface: Hsla,
    pub surface_container_lowest: Hsla,
    pub surface_container_low: Hsla,
    pub surface_container: Hsla,
    pub surface_container_high: Hsla,
    pub surface_container_highest: Hsla,

    pub on_surface: Hsla,
    pub on_surface_variant: Hsla,
    pub outline: Hsla,
    pub outline_variant: Hsla,

    pub success: Hsla,
    pub success_container: Hsla,
    pub warning: Hsla,
    pub warning_container: Hsla,
    pub error: Hsla,
    pub error_container: Hsla,
}

fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

impl M3Palette {
    pub fn from_seed(seed: SeedColor, dark: bool) -> Self {
        let (primary, on_primary, primary_container, on_primary_container, secondary_container, on_secondary_container) =
            match (seed, dark) {
                // Indigo (默认：类似 Google Material 3 经典靛蓝)
                (SeedColor::Indigo, false) => (
                    c(0x4355B9),
                    c(0xFFFFFF),
                    c(0xDEE0FF),
                    c(0x00105C),
                    c(0xE1E0F9),
                    c(0x191A2C),
                ),
                (SeedColor::Indigo, true) => (
                    c(0xBAC3FF),
                    c(0x0B218A),
                    c(0x293CA0),
                    c(0xDEE0FF),
                    c(0x444559),
                    c(0xE1E0F9),
                ),
                // Google Blue
                (SeedColor::Blue, false) => (
                    c(0x1A73E8),
                    c(0xFFFFFF),
                    c(0xD3E3FD),
                    c(0x041E49),
                    c(0xC2E7FF),
                    c(0x001D35),
                ),
                (SeedColor::Blue, true) => (
                    c(0xA8C7FA),
                    c(0x062E6F),
                    c(0x0842A0),
                    c(0xD3E3FD),
                    c(0x004A77),
                    c(0xC2E7FF),
                ),
                // Teal
                (SeedColor::Teal, false) => (
                    c(0x006A6A),
                    c(0xFFFFFF),
                    c(0x9CF1F0),
                    c(0x002020),
                    c(0xCCE8E7),
                    c(0x051F1F),
                ),
                (SeedColor::Teal, true) => (
                    c(0x80D5D4),
                    c(0x003737),
                    c(0x004F4F),
                    c(0x9CF1F0),
                    c(0x324B4B),
                    c(0xCCE8E7),
                ),
                // Violet
                (SeedColor::Violet, false) => (
                    c(0x6750A4),
                    c(0xFFFFFF),
                    c(0xEADDFF),
                    c(0x21005D),
                    c(0xE8DEF8),
                    c(0x1D192B),
                ),
                (SeedColor::Violet, true) => (
                    c(0xD0BCFF),
                    c(0x381E72),
                    c(0x4F378B),
                    c(0xEADDFF),
                    c(0x4A4458),
                    c(0xE8DEF8),
                ),
                // Rose
                (SeedColor::Rose, false) => (
                    c(0xB3265A),
                    c(0xFFFFFF),
                    c(0xFFD9E2),
                    c(0x3E001D),
                    c(0xF9D8E0),
                    c(0x2B151C),
                ),
                (SeedColor::Rose, true) => (
                    c(0xFFB1C8),
                    c(0x650033),
                    c(0x8E0D43),
                    c(0xFFD9E2),
                    c(0x5B3F47),
                    c(0xF9D8E0),
                ),
            };

        if dark {
            Self {
                is_dark: true,
                primary,
                on_primary,
                primary_container,
                on_primary_container,
                secondary_container,
                on_secondary_container,
                surface: c(0x121318),
                surface_container_lowest: c(0x0D0E13),
                surface_container_low: c(0x1A1B21),
                surface_container: c(0x1E1F25),
                surface_container_high: c(0x282930),
                surface_container_highest: c(0x33343B),
                on_surface: c(0xE3E2E9),
                on_surface_variant: c(0xC5C6D0),
                outline: c(0x8F909A),
                outline_variant: c(0x45464F),
                success: c(0x7DDC9A),
                success_container: c(0x153D24),
                warning: c(0xF4C56A),
                warning_container: c(0x413210),
                error: c(0xFFB4AB),
                error_container: c(0x690005),
            }
        } else {
            Self {
                is_dark: false,
                primary,
                on_primary,
                primary_container,
                on_primary_container,
                secondary_container,
                on_secondary_container,
                surface: c(0xFAF8FF),
                surface_container_lowest: c(0xFFFFFF),
                surface_container_low: c(0xF3F2FA),
                surface_container: c(0xEDECF5),
                surface_container_high: c(0xE7E6EF),
                surface_container_highest: c(0xE1E0EA),
                on_surface: c(0x1A1B21),
                on_surface_variant: c(0x45464F),
                outline: c(0x767680),
                outline_variant: c(0xC5C6D0),
                success: c(0x146C2E),
                success_container: c(0xC4EED0),
                warning: c(0x9A6700),
                warning_container: c(0xFFF0C2),
                error: c(0xB3261E),
                error_container: c(0xF9DEDC),
            }
        }
    }

    pub fn seed_preview_color(seed: SeedColor) -> Hsla {
        match seed {
            SeedColor::Indigo => c(0x4355B9),
            SeedColor::Blue => c(0x1A73E8),
            SeedColor::Teal => c(0x006A6A),
            SeedColor::Violet => c(0x6750A4),
            SeedColor::Rose => c(0xB3265A),
        }
    }
}
