use self::Page::*;
use super::winui_gallery::*;

// The sidebar groups match Gallery ControlInfoData.json. "items" are the locally
// implemented samples; the category card grid also includes upstream references.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    Home,
    All,
    SearchResults,
    Reference(usize),
    Category(usize),
    Button,
    CheckBox,
    ComboBox,
    ContentDialog,
    DropDownButton,
    Expander,
    InfoBar,
    ListView,
    Materials,
    MenuFlyout,
    NavigationView,
    ProgressBar,
    RadioButton,
    ScrollView,
    ScrollViewer,
    Settings,
    SettingsCard,
    SettingsExpander,
    Slider,
    TextBox,
    TitleBar,
    ToggleSwitch,
    ToolTip,
}

pub struct Category {
    pub title: &'static str,
    pub icon: &'static str,
    pub items: &'static [Page],
}

pub const CATEGORIES: &[Category] = &[
    Category {
        title: "Basic input",
        icon: BASIC_INPUT_ICON,
        items: &[
            Button,
            CheckBox,
            ComboBox,
            DropDownButton,
            RadioButton,
            Slider,
            ToggleSwitch,
        ],
    },
    Category {
        title: "Collections",
        icon: COLLECTIONS_ICON,
        items: &[ListView],
    },
    Category {
        title: "Date & time",
        icon: DATE_AND_TIME_ICON,
        items: &[],
    },
    Category {
        title: "Dialogs & flyouts",
        icon: DIALOGS_AND_FLYOUTS_ICON,
        items: &[ContentDialog],
    },
    Category {
        title: "Layout",
        icon: LAYOUT_ICON,
        items: &[Expander, SettingsCard, SettingsExpander],
    },
    Category {
        title: "Media",
        icon: MEDIA_ICON,
        items: &[],
    },
    Category {
        title: "Menus & toolbars",
        icon: MENUS_AND_TOOLBARS_ICON,
        items: &[MenuFlyout],
    },
    Category {
        title: "Motion",
        icon: MOTION_ICON,
        items: &[],
    },
    Category {
        title: "Navigation",
        icon: NAVIGATION_ICON,
        items: &[NavigationView],
    },
    Category {
        title: "Scrolling",
        icon: SCROLLING_ICON,
        items: &[ScrollView, ScrollViewer],
    },
    Category {
        title: "Shell",
        icon: SHELL_ICON,
        items: &[],
    },
    Category {
        title: "Status & info",
        icon: STATUS_AND_INFO_ICON,
        items: &[InfoBar, ProgressBar, ToolTip],
    },
    Category {
        title: "Styles",
        icon: STYLES_ICON,
        items: &[],
    },
    Category {
        title: "System",
        icon: SYSTEM_ICON,
        items: &[],
    },
    Category {
        title: "Text",
        icon: TEXT_ICON,
        items: &[TextBox],
    },
    Category {
        title: "Windowing",
        icon: MULTIPLE_WINDOWS_ICON,
        items: &[TitleBar],
    },
];

impl Page {
    pub fn category_index(self) -> Option<usize> {
        match self {
            Category(i) => Some(i),
            _ => None,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Home => "Home",
            All => "All",
            SearchResults => "Search results",
            Reference(index) => super::home::details(index).title,
            Category(i) => CATEGORIES[i].title,
            Button => "Button",
            CheckBox => "CheckBox",
            ComboBox => "ComboBox",
            ContentDialog => "ContentDialog",
            DropDownButton => "DropDownButton",
            Expander => "Expander",
            InfoBar => "InfoBar",
            ListView => "ListView",
            Materials => "Materials",
            MenuFlyout => "MenuFlyout",
            NavigationView => "NavigationView",
            ProgressBar => "ProgressBar",
            RadioButton => "RadioButton",
            ScrollView => "Navigation scrolling",
            ScrollViewer => "ScrollViewer",
            Settings => "Settings",
            SettingsCard => "SettingsCard",
            SettingsExpander => "SettingsExpander",
            Slider => "Slider",
            TextBox => "TextBox",
            TitleBar => "TitleBar",
            ToggleSwitch => "ToggleSwitch",
            ToolTip => "ToolTip",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Home => "Explore Fluent controls and examples built in Rust with GPUI.",
            All => "Browse every control available in this Gallery.",
            SearchResults => "Controls and samples matching your search.",
            Reference(index) => super::home::details(index).description,
            Category(_) => "Choose a control to open its interactive sample.",
            Button => "Standard, accent and subtle actions.",
            CheckBox => "Two-state and indeterminate selections.",
            ComboBox => "Choose a value from an animated drop-down list.",
            ContentDialog => "Show a modal dialog and choose an action.",
            DropDownButton => "A button that displays a flyout of choices when clicked.",
            Expander => "Reveal or hide additional content.",
            InfoBar => "Show a non-blocking status message.",
            ListView => "Select from a vertical collection of items.",
            Materials => "Compare Windows backdrops and in-app material fallbacks.",
            MenuFlyout => "Open commands from a button or a context menu.",
            NavigationView => "Organize pages and items in an adaptive navigation pane.",
            ProgressBar => "Indicate progress toward completion.",
            RadioButton => "Choose one option from a group.",
            ScrollView => "Try the independently scrolling zones of NavigationView.",
            ScrollViewer => "Scroll content with a wheel, thumb drag, or keyboard.",
            Settings => "Change the Gallery's appearance.",
            SettingsCard => "Compose a Windows Community Toolkit settings row.",
            SettingsExpander => "Reveal grouped Windows Community Toolkit settings.",
            Slider => "Choose a value in a continuous range.",
            TextBox => "Enter, select or clear a line of text.",
            TitleBar => "Combine window chrome with navigation controls.",
            ToggleSwitch => "Turn an option on or off.",
            ToolTip => "Describe an element when the pointer rests over it.",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Home => "\u{e80f}",
            Category(i) => CATEGORIES[i].icon,
            All => ALL_ICON,
            Button | DropDownButton => BASIC_INPUT_ICON,
            SearchResults => "\u{e721}",
            Reference(_) => "\u{e943}",
            CheckBox => "\u{e73e}",
            ComboBox | Expander => "\u{e70d}",
            ContentDialog | TitleBar => "\u{e737}",
            InfoBar | ToolTip => "\u{e946}",
            ListView => "\u{e8fd}",
            Materials => "\u{e790}",
            MenuFlyout | NavigationView => "\u{e700}",
            ProgressBar | Slider | RadioButton => "\u{e9e9}",
            ScrollView | ScrollViewer => "\u{e9f3}",
            Settings | SettingsCard | SettingsExpander => "\u{e713}",
            TextBox => "\u{e8d2}",
            ToggleSwitch => "\u{e7f4}",
        }
    }
}

pub fn search(query: &str) -> Vec<Page> {
    let tokens: Vec<_> = query.split_whitespace().map(str::to_lowercase).collect();
    if tokens.is_empty() {
        return Vec::new();
    }
    let mut matches: Vec<_> = all_controls()
        .into_iter()
        .filter(|page| {
            let title = page.title().to_lowercase();
            let tags: Vec<_> = search_tags(page.title())
                .iter()
                .map(|tag| tag.to_lowercase())
                .collect();
            tokens
                .iter()
                .all(|token| title.contains(token) || tags.iter().any(|tag| tag.contains(token)))
        })
        .collect();
    let query = query.trim().to_lowercase();
    matches.sort_by_key(|page| !page.title().to_lowercase().starts_with(&query));
    matches
}

pub fn all_controls() -> Vec<Page> {
    let mut items: Vec<_> = CATEGORIES
        .iter()
        .flat_map(|c| c.items.iter().copied())
        .collect();
    items.sort_by_key(|page| page.title().to_ascii_lowercase());
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_matches_all_words_across_titles_and_winui_tags() {
        assert_eq!(search("RADIO option"), vec![RadioButton]);
        assert_eq!(search(" three   STATE "), vec![CheckBox]);
        assert!(search("radio unknown").is_empty());
        assert!(search("   ").is_empty());
    }

    #[test]
    fn all_index_lists_each_registered_sample_once_in_alphabetical_order() {
        let items = all_controls();
        assert_eq!(items.len(), 21);
        for page in [Button, CheckBox, DropDownButton, RadioButton] {
            assert_eq!(items.iter().filter(|&&item| item == page).count(), 1);
        }
        assert!(items.windows(2).all(
            |pair| pair[0].title().to_ascii_lowercase() < pair[1].title().to_ascii_lowercase()
        ));
        assert!(items.contains(&NavigationView));
        assert!(items.contains(&ContentDialog));
        assert!(items.contains(&DropDownButton));
        assert!(items.contains(&MenuFlyout));
        assert_eq!(search("flyout button"), vec![DropDownButton]);
    }
}
