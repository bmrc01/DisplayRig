use serde::{Deserialize, Serialize};
use windows::Win32::{
    Globalization::GetUserDefaultUILanguage, System::SystemServices::LANG_PORTUGUESE,
};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) enum Language {
    #[serde(rename = "pt-BR")]
    Portuguese,
    #[serde(rename = "en")]
    English,
    #[default]
    #[serde(rename = "system", other)]
    System,
}

fn system_locale(language_id: u16) -> &'static str {
    // PRIMARYLANGID uses the low 10 bits, regardless of the regional variant.
    if u32::from(language_id) & 0x03ff == LANG_PORTUGUESE {
        "pt-BR"
    } else {
        "en"
    }
}

impl Language {
    pub(crate) fn apply(self) {
        rust_i18n::set_locale(match self {
            // SAFETY: This reads the current user's UI language without any arguments.
            Self::System => system_locale(unsafe { GetUserDefaultUILanguage() }),
            Self::English => "en",
            Self::Portuguese => "pt-BR",
        });
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::System => text("system"),
            Self::English => text("english"),
            Self::Portuguese => text("portuguese"),
        }
    }
}

// GPUI keeps static labels across frames. Embedded catalogs borrow their text.
pub(crate) fn text(key: &'static str) -> &'static str {
    match rust_i18n::t!(key) {
        std::borrow::Cow::Borrowed(label) => label,
        std::borrow::Cow::Owned(_) => unreachable!("static catalog without interpolation"),
    }
}

pub(crate) fn decimal(value: f64) -> String {
    let number = format!("{value:.3}");
    if &*rust_i18n::locale() == "pt-BR" {
        number.replace('.', ",")
    } else {
        number
    }
}

macro_rules! tr {
    ($key:literal) => { crate::i18n::text($key) };
    ($key:literal, $($args:tt)+) => { rust_i18n::t!($key, $($args)+).into_owned() };
}

#[cfg(test)]
#[test]
fn system_language_uses_portuguese_or_falls_back_to_english() {
    assert_eq!(system_locale(0x0416), "pt-BR"); // Brazil
    assert_eq!(system_locale(0x0816), "pt-BR"); // Portugal
    assert_eq!(system_locale(0x0409), "en"); // US
    assert_eq!(system_locale(0x040c), "en"); // France
    assert_eq!(system_locale(0), "en");
}
