use self::Page::*;

// Sections match the WinUI Gallery's ControlInfoData.json; only implemented
// samples are registered. This registry drives the sidebar and both indexes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    Home,
    All,
    Category(usize),
    Button,
    CheckBox,
    ComboBox,
    ContentDialog,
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
        icon: "\u{e8a5}",
        items: &[Button, CheckBox, ComboBox, RadioButton, Slider, ToggleSwitch],
    },
    Category {
        title: "Collections",
        icon: "\u{e8fd}",
        items: &[ListView],
    },
    Category {
        title: "Dialogs & flyouts",
        icon: "\u{e8a7}",
        items: &[ContentDialog],
    },
    Category {
        title: "Layout",
        icon: "\u{e8a9}",
        items: &[Expander, SettingsCard, SettingsExpander],
    },
    Category {
        title: "Menus & toolbars",
        icon: "\u{e700}",
        items: &[MenuFlyout],
    },
    Category {
        title: "Navigation",
        icon: "\u{e71d}",
        items: &[NavigationView],
    },
    Category {
        title: "Scrolling",
        icon: "\u{e9f3}",
        items: &[ScrollView, ScrollViewer],
    },
    Category {
        title: "Status & info",
        icon: "\u{e946}",
        items: &[InfoBar, ProgressBar, ToolTip],
    },
    Category {
        title: "Text",
        icon: "\u{e8d2}",
        items: &[TextBox],
    },
    Category {
        title: "Windowing",
        icon: "\u{e737}",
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
            Category(i) => CATEGORIES[i].title,
            Button => "Button",
            CheckBox => "CheckBox",
            ComboBox => "ComboBox",
            ContentDialog => "ContentDialog",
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
            Category(_) => "Choose a control to open its interactive sample.",
            Button => "Standard, accent and subtle actions.",
            CheckBox => "Two-state and indeterminate selections.",
            ComboBox => "Choose a value from an animated drop-down list.",
            ContentDialog => "Show a modal dialog and choose an action.",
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
            Button | All => "\u{e8a5}",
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
    fn all_index_lists_each_registered_sample_once_in_alphabetical_order() {
        let items = all_controls();
        assert_eq!(items.len(), 20);
        for page in [Button, CheckBox, RadioButton] {
            assert_eq!(items.iter().filter(|&&item| item == page).count(), 1);
        }
        assert!(items.windows(2).all(
            |pair| pair[0].title().to_ascii_lowercase() < pair[1].title().to_ascii_lowercase()
        ));
        assert!(items.contains(&NavigationView));
        assert!(items.contains(&ContentDialog));
        assert!(items.contains(&MenuFlyout));
    }
}
