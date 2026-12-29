//! Interactive counterparts to the stock WinUI Gallery v3.0.4 examples.
//! Source: https://github.com/microsoft/WinUI-Gallery/tree/v3.0.4/WinUIGallery/Samples
use fluent_gpui::{
    Button, ButtonTheme, ButtonVariant, CheckBox, CheckState, ComboBox, ComboBoxItem,
    ContentDialog, DialogAction, DropDownButton, Expander, FluentTooltip, InfoBar, InfoSeverity,
    ListView, MenuFlyout, MenuFlyoutItem, NavigationTheme, NavigationView, NavigationViewItem,
    PaneDisplayMode, ProgressBar, RadioButtons, Slider, TextBox, TitleBar, ToggleSwitch,
};
use gpui::{
    AnyElement, App, Context, Div, ElementId, Entity, FontWeight, IntoElement, Rgba, Window, div,
    prelude::*, px, rgb, rgba,
};

use super::{Gallery, Page, combo_box_theme, microsoft_icon};

const COLORS: [&str; 4] = ["Blue", "Green", "Red", "Yellow"];
const COLOR_VALUES: [u32; 4] = [0x0000ff, 0x008000, 0xff0000, 0xffff00];
const FONT_NAMES: [&str; 7] = [
    "Arial",
    "Calibri",
    "Comic Sans MS",
    "Segoe UI",
    "Times New Roman",
    "Verdana",
    "Wingdings",
];
const FONT_SIZES: [u32; 7] = [8, 10, 12, 14, 18, 24, 36];
const RADIO_OPTIONS: [&str; 3] = ["Option 1", "Option 2", "Option 3"];
const RADIO_COLORS: [&str; 3] = ["Green", "Yellow", "White"];
const SEVERITIES: [&str; 4] = ["Informational", "Success", "Warning", "Error"];
const MESSAGE: &str =
    "Essential app message for your users to be informed of, acknowledge, or take action on.";
const FONT_SAMPLE: &str = "You can set the font used for this text.";
const SORTS: [&str; 3] = ["By rating", "By match", "By distance"];
const CONTACTS: [(&str, &str); 15] = [
    ("Kendall Collins", "Adatum Corporation"),
    ("Henry Ross", "Adventure Works Cycles"),
    ("Vance DeLeon", "Alpine Ski House"),
    ("Victoria Burke", "Bellows College"),
    ("Amber Rodriguez", "Best For You Organics Company"),
    ("Amari Rivera", "Contoso, Ltd."),
    ("Jessie Irwin", "Contoso Pharmaceuticals"),
    ("Quinn Campbell", "Contoso Suites"),
    ("Olivia Wilson", "Consolidated Messenger"),
    ("Ana Bowman", "Fabrikam, Inc."),
    ("Shawn Hughes", "Fabrikam Residences"),
    ("Oscar Ward", "First Up Consultants"),
    ("Madison Butler", "Fourth Coffee"),
    ("Graham Barnes", "Graphic Design Institute"),
    ("Anthony Ivanov", "Humongous Insurance"),
];

pub(super) struct DemoState {
    disable_button: bool,
    button_clicked: [bool; 2],
    check: [CheckState; 2],
    all_check: [bool; 3],
    radio: Option<usize>,
    radio_colors: [usize; 2],
    color: Option<usize>,
    font: usize,
    font_size: usize,
    toggle: [bool; 2],
    slider: [f32; 3],
    slider_snap: usize,
    expander: [bool; 2],
    progress: f32,
    progress_state: usize,
    info_open: [bool; 3],
    severity: usize,
    message_size: usize,
    info_action: usize,
    info_icon: bool,
    info_closable: bool,
    dialog: Option<usize>,
    dialog_result: [Option<DialogAction>; 2],
    list_selection_mode: usize,
    list_selected: Option<usize>,
    sort: Option<usize>,
    menu_repeat: bool,
    menu_shuffle: bool,
    menu_action: Option<usize>,
    menu_accel_action: Option<usize>,
    menu_orientation: usize,
    menu_icon_size: usize,
    dropdown_action: [Option<usize>; 2],
    text_fields: [Entity<TextBox>; 3],
    title_bar_fields: [Entity<TextBox>; 3],
    _title_bar_inputs: [gpui::Subscription; 2],
    title_bar_back: bool,
    title_bar_pane: bool,
    navigation_selected: [Option<usize>; 2],
}

impl DemoState {
    pub(super) fn sync_text_theme(
        &self,
        light: bool,
        accent: Rgba,
        selection: Rgba,
        cx: &mut Context<Gallery>,
    ) {
        for field in self.text_fields.iter().chain(&self.title_bar_fields) {
            field.update(cx, |field, cx| {
                field.set_theme(light, accent, selection, cx)
            });
        }
    }

    pub(super) fn new(cx: &mut Context<Gallery>) -> Self {
        let title_bar_fields = [
            cx.new(|cx| TextBox::new("Fluent GPUI Gallery", cx).header("Title")),
            cx.new(|cx| TextBox::new("Preview", cx).header("Subtitle")),
            cx.new(|cx| {
                TextBox::new("", cx)
                    .placeholder("Search...")
                    .query_button(|_, _| {})
            }),
        ];
        let title_bar_inputs =
            std::array::from_fn(|i| cx.observe(&title_bar_fields[i], |_, _, cx| cx.notify()));
        Self {
            disable_button: false,
            button_clicked: [false; 2],
            check: [CheckState::Unchecked; 2],
            all_check: [false, true, false],
            radio: None,
            radio_colors: [0, 1],
            color: None,
            font: 2,
            font_size: 2,
            toggle: [false, true],
            slider: [0., 800., 0.],
            slider_snap: 0,
            expander: [false; 2],
            progress: 0.,
            progress_state: 0,
            info_open: [true; 3],
            severity: 0,
            message_size: 1,
            info_action: 0,
            info_icon: true,
            info_closable: true,
            dialog: None,
            dialog_result: [None, None],
            list_selection_mode: 1,
            list_selected: None,
            sort: None,
            menu_repeat: true,
            menu_shuffle: true,
            menu_action: None,
            menu_accel_action: None,
            menu_orientation: 1,
            menu_icon_size: 1,
            dropdown_action: [None, None],
            text_fields: [
                cx.new(|cx| TextBox::new("", cx)),
                cx.new(|cx| {
                    TextBox::new("", cx)
                        .header("Enter your name:")
                        .placeholder("Name")
                }),
                cx.new(|cx| TextBox::new("I am super excited to be here!", cx).read_only(true)),
            ],
            title_bar_fields,
            _title_bar_inputs: title_bar_inputs,
            title_bar_back: false,
            title_bar_pane: false,
            navigation_selected: [None, None],
        }
    }
}

fn event<T: 'static>(
    cx: &Context<Gallery>,
    update: impl Fn(&mut DemoState, T) + 'static,
) -> Box<dyn Fn(T, &mut Window, &mut App)> {
    let view = cx.entity().downgrade();
    Box::new(move |value, _, cx| {
        let _ = view.update(cx, |view, cx| {
            update(&mut view.demo_samples, value);
            cx.notify();
        });
    })
}

fn click(
    cx: &Context<Gallery>,
    update: impl Fn(&mut DemoState) + 'static,
) -> Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut App)> {
    let changed = event(cx, move |state, _: ()| update(state));
    Box::new(move |_, w, cx| changed((), w, cx))
}

fn column() -> Div {
    div().w_full().flex().flex_col().gap(px(20.))
}

fn row() -> Div {
    div().flex().flex_wrap().items_center().gap(px(12.))
}

fn example(light: bool, title: &str, content: impl IntoElement) -> Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(
            div()
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.to_owned()),
        )
        .child(
            div()
                .w_full()
                .border_1()
                .rounded(px(8.))
                .border_color(rgba(if light { 0x00000018 } else { 0xffffff16 }))
                .bg(rgb(if light { 0xf3f3f3 } else { 0x202020 }))
                .p(px(16.))
                .child(content),
        )
}

struct Visual<'a, 'b> {
    light: bool,
    accent: Rgba,
    cx: &'a Context<'b, Gallery>,
}

impl Visual<'_, '_> {
    fn button(&self, id: impl Into<ElementId>, text: &'static str) -> Button {
        Button::new(id, text).theme(
            (if self.light {
                ButtonTheme::light()
            } else {
                ButtonTheme::dark()
            })
            .with_accent(self.accent),
        )
    }
    fn check(&self, id: impl Into<ElementId>, text: &'static str, state: CheckState) -> CheckBox {
        CheckBox::new(id, text)
            .state(state)
            .light_theme(self.light)
            .with_accent(self.accent)
    }
    fn checkbox(&self, id: impl Into<ElementId>, text: &'static str, state: bool) -> CheckBox {
        self.check(
            id,
            text,
            if state {
                CheckState::Checked
            } else {
                CheckState::Unchecked
            },
        )
    }
    fn combo(
        &self,
        id: impl Into<ElementId>,
        label: &'static str,
        options: impl IntoIterator<Item = impl Into<gpui::SharedString>>,
        selected: Option<usize>,
    ) -> ComboBox<usize> {
        ComboBox::new(id, label)
            .items(
                options
                    .into_iter()
                    .enumerate()
                    .map(|(i, text)| ComboBoxItem::new(i, text)),
            )
            .selected(selected)
            .theme(combo_box_theme(self.light))
    }
    fn radio<const N: usize>(
        &self,
        id: &'static str,
        label: &'static str,
        options: [&'static str; N],
        selected: Option<usize>,
    ) -> RadioButtons {
        RadioButtons::new(id, label, options)
            .selected_option(selected)
            .light_theme(self.light)
            .with_accent(self.accent)
    }
    fn slider(&self, id: &'static str, label: &'static str, value: f32) -> Slider {
        Slider::new(id, label)
            .value(value)
            .light_theme(self.light)
            .with_accent(self.accent)
    }
    fn info(&self, id: &'static str, message: impl Into<gpui::SharedString>) -> InfoBar {
        InfoBar::new(id, "Title", message)
            .light_theme(self.light)
            .with_accent(self.accent)
    }
}

fn check_message(value: CheckState, simple: bool) -> &'static str {
    match (value, simple) {
        (CheckState::Checked, true) => "You checked the box.",
        (CheckState::Unchecked, true) => "You unchecked the box.",
        (CheckState::Checked, _) => "CheckBox is checked.",
        (CheckState::Unchecked, _) => "CheckBox is unchecked.",
        _ => "CheckBox state is indeterminate.",
    }
}

fn info_section(
    visual: &Visual<'_, '_>,
    state: &DemoState,
    index: usize,
    title: &str,
    bar: InfoBar,
    options: impl IntoElement,
) -> Div {
    let cx = visual.cx;
    let close = if index == 2 {
        state.info_closable
    } else {
        true
    };
    let bar = if close {
        let changed = event(cx, move |s, _: ()| s.info_open[index] = false);
        bar.on_close(move |w, cx| changed((), w, cx))
    } else {
        bar
    };
    example(
        visual.light,
        title,
        column()
            .when(state.info_open[index], |el| el.child(bar))
            .child(
                row()
                    .child(
                        visual
                            .checkbox(("open-info", index), "Is Open", state.info_open[index])
                            .on_state_changed(event(cx, move |s, v| {
                                s.info_open[index] = v == CheckState::Checked
                            })),
                    )
                    .child(options),
            ),
    )
}

pub(super) fn render(page: Page, view: &Gallery, cx: &Context<Gallery>) -> Option<AnyElement> {
    let s = &view.demo_samples;
    let light = view.light;
    let accent = combo_box_theme(light).accent;
    let v = Visual { light, accent, cx };
    let out=match page {
        Page::RadioButton => {
            let bg=[0x008000,0xffff00,0xffffff][s.radio_colors[0]];
            let border=[0x006400,0xffd700,0xffffff][s.radio_colors[1]];
            column().child(example(light,"A group of radio buttons", column()
                .child(div().child("Options:").child(v.radio("sample-radio","Options",RADIO_OPTIONS,s.radio)
                    .on_selection_changed(event(cx,|s,i|s.radio=Some(i)))))
                .child(s.radio.map_or_else(||"Select an option.".to_owned(),|i|format!("You selected {}",RADIO_OPTIONS[i])))))
                .child(example(light,"Radio buttons from a list of strings", column()
                    .child(div().child("Background").child(v.radio("sample-radio-bg","Background",RADIO_COLORS,Some(s.radio_colors[0])).max_columns(3)
                        .on_selection_changed(event(cx,|s,i|s.radio_colors[0]=i))))
                    .child(div().child("Border").child(v.radio("sample-radio-border","Border",RADIO_COLORS,Some(s.radio_colors[1])).max_columns(3)
                        .on_selection_changed(event(cx,|s,i|s.radio_colors[1]=i))))
                    .child(div().w_full().h(px(50.)).border(px(10.)).border_color(rgb(border)).bg(rgb(bg)))))
        }
        Page::Button => column()
            .child(example(light,"A standard button",row()
                .child(v.button("sample-btn","Standard XAML button").enabled(!s.disable_button)
                    .on_click(click(cx,|s|s.button_clicked[0]=true)))
                .when(s.button_clicked[0],|el|el.child("You clicked the button."))
                .child(v.checkbox("sample-btn-disabled","Disable button",s.disable_button)
                    .on_state_changed(event(cx,|s,value|s.disable_button=value==CheckState::Checked)))))
            .child(example(light,"A button with an image",row()
                .child(v.button("sample-btn-image","").icon(microsoft_icon("\u{e8b7}"))
                    .on_click(click(cx,|s|s.button_clicked[1]=true)))
                .when(s.button_clicked[1],|el|el.child("You clicked the button."))))
            .child(example(light,"Built-in button styles",row()
                .child(v.button("sample-btn-accent","Accent style button").variant(ButtonVariant::Accent))
                .child(v.button("sample-btn-subtle","Subtle style button").variant(ButtonVariant::Subtle))))
            .child(example(light,"Wrapping button text",column()
                .child(v.button("sample-btn-wrap","This is some text that is too long and will get cut off without wrapping").customize(|e|e.max_w(px(240.)).whitespace_normal()))
                .child(v.button("sample-btn-wrap-2","This is another text that would result in being cut off without wrapping").customize(|e|e.max_w(px(240.)).whitespace_normal())))),
        Page::CheckBox => {
            let mut body=column();
            for (i,(title,label)) in [("A two-state CheckBox","Two-state CheckBox"),("A three-state CheckBox","Three-state CheckBox")].into_iter().enumerate() {
                body=body.child(example(light,title,row()
                    .child(v.check(("sample-check",i),label,s.check[i]).three_state(i==1)
                        .on_state_changed(event(cx,move|s,value|s.check[i]=value)))
                    .child(check_message(s.check[i],i==0))));
            }
            let all=s.all_check.iter().filter(|v|**v).count();
            body.child(example(light,"Using a three-state CheckBox as Select all",column()
                .child(v.check("sample-check-all","Select all",match all {0=>CheckState::Unchecked,3=>CheckState::Checked,_=>CheckState::Indeterminate})
                   .on_state_changed(event(cx,|s,_|s.all_check=[!s.all_check.iter().all(|v|*v);3])))
                .child(RADIO_OPTIONS.into_iter().enumerate().fold(div().flex().flex_col().pl(px(28.)).gap(px(6.)),|el,(i,label)|{
                   el.child(v.checkbox(("sample-check-option",i),label,s.all_check[i])
                       .on_state_changed(event(cx,move |s,value|s.all_check[i]=value==CheckState::Checked)))
                }))))
        }
        Page::ComboBox => column()
            .child(example(light,"A ComboBox with inline items",row()
                .child(v.combo("sample-combo-color","Colors",COLORS,s.color).placeholder("Pick a color")
                   .on_selection_changed(event(cx,|s,i|s.color=Some(i))))
                .child(div().size(px(40.)).bg(rgb(s.color.map_or(0xffffff,|i|COLOR_VALUES[i]))))))
            .child(example(light,"A ComboBox with a data source",row()
                .child(v.combo("sample-combo-font","Font",FONT_NAMES,Some(s.font)).on_selection_changed(event(cx,|s,i|s.font=i)))
                .child(div().font_family(FONT_NAMES[s.font]).child(FONT_SAMPLE))))
            .child(example(light,"Choose a font size",row()
                .child(v.combo("sample-combo-size","Font Size",FONT_SIZES.map(|i|i.to_string()),Some(s.font_size))
                    .on_selection_changed(event(cx,|s,i|s.font_size=i)))
                .child(div().text_size(px(FONT_SIZES[s.font_size] as f32)).child("You can set the font size used for this text.")))),
        Page::ToggleSwitch => column()
            .child(example(light,"A simple ToggleSwitch",ToggleSwitch::new("sample-toggle","Simple ToggleSwitch")
                .state_labels("Off","On").on(s.toggle[0]).light_theme(light).with_accent(accent).on_changed(event(cx,|s,on|s.toggle[0]=on))))
            .child(example(light,"A ToggleSwitch with custom content",div().flex().flex_col().gap(px(8.))
                .child("Toggle work").child(row()
                .child(ToggleSwitch::new("sample-toggle-custom","Toggle work").state_labels("Do work","Working")
                    .on(s.toggle[1]).light_theme(light).with_accent(accent).on_changed(event(cx,|s,on|s.toggle[1]=on)))
                .when(s.toggle[1],|el|el.child(div().size(px(16.)).rounded_full().border_2().border_color(accent).border_t_0()))))),
        Page::Slider => column()
            .child(example(light,"A simple Slider",row().child(v.slider("sample-slider","Slider",s.slider[0])
                .on_changed(event(cx,|s,value|s.slider[0]=value))).child(format!("{:.0}",s.slider[0]))))
            .child(example(light,"A Slider with a range",column().child("Control header")
                .child(row().child(v.slider("sample-slider-range","Control header",s.slider[1]).range(500.,1000.,10.)
                    .on_changed(event(cx,|s,value|s.slider[1]=value))).child(format!("{:.0}",s.slider[1])))
                .child("Minimum: 500 · Maximum: 1000 · StepFrequency: 10")))
            .child(example(light,"A Slider with ticks",column()
                .child(row().child(v.slider("sample-slider-ticks","Slider with ticks",s.slider[2])
                    .range(0.,100.,if s.slider_snap==0 {1.} else {20.}).on_changed(event(cx,|s,value|s.slider[2]=value)))
                    .child(format!("{:.0}",s.slider[2])))
                .child(div().w(px(240.)).flex().justify_between().children((0..=5).map(|_|div().h(px(5.)).w(px(1.)).bg(accent))))
                .child(div().child("Snaps to:").child(v.radio("sample-slider-snap","Snaps to",["StepValues","Ticks"],Some(s.slider_snap)).max_columns(2)
                    .on_selection_changed(event(cx,|s,i|s.slider_snap=i)))))),
        Page::Expander => column()
            .child(example(light,"An Expander with a text header and content",Expander::new("sample-expander","This text is in the header","This is in the content")
                .expanded(s.expander[0]).light_theme(light).on_changed(event(cx,|s,open|s.expander[0]=open))))
            .child(example(light,"An Expander with aligned content",Expander::new("sample-expander-alignment",
                "This text is centered",div().child("And this text is left aligned"))
                .expanded(s.expander[1]).light_theme(light).on_changed(event(cx,|s,open|s.expander[1]=open)))),
        Page::ToolTip => column()
            .child(example(light,"A button with a simple tooltip",v.button("sample-tooltip-button","Show a simple ToolTip.")
                .customize(move|el|el.tooltip(move|_,cx|cx.new(|_|FluentTooltip::new("Simple ToolTip",light)).into()))))
            .child(example(light,"A TextBlock with a tooltip",div().id("sample-tooltip-text").child("TextBlock with an offset ToolTip.")
                .tooltip(move|_,cx|cx.new(|_|FluentTooltip::new("Offset information.",light)).into()))),
        Page::ProgressBar => column()
            .child(example(light,"Indeterminate progress",column()
                .child(ProgressBar::indeterminate("sample-progress-indeterminate","Progress state")
                    .animation_paused(s.progress_state!=0)
                    .light_theme(light).with_accent(if s.progress_state==2 { rgb(0xc42b1c) } else if s.progress_state==1 { rgb(0x9d5d00) } else { accent }))
                .child(div().child("Progress state").child(v.radio("sample-progress-state","Progress state",["Running","Paused","Error"],Some(s.progress_state))
                    .on_selection_changed(event(cx,|s,value|s.progress_state=value))))))
            .child(example(light,"Determinate progress",column()
                .child(ProgressBar::new("sample-progress-value","Progress",s.progress).light_theme(light).with_accent(accent))
                .child(row().child("Progress").child(v.slider("sample-progress-adjust","Progress",s.progress)
                    .on_changed(event(cx,|s,value|s.progress=value))).child(format!("{:.0}%",s.progress))))),
        Page::InfoBar => column()
            .child(info_section(&v,s,0,"A closable InfoBar with different severities",v.info("sample-info-severity",MESSAGE)
                .severity([InfoSeverity::Informational,InfoSeverity::Success,InfoSeverity::Warning,InfoSeverity::Error][s.severity]),
                v.combo("sample-info-severity-options","Severity",SEVERITIES,Some(s.severity))
                   .on_selection_changed(event(cx,|s,i|s.severity=i))))
            .child(info_section(&v,s,1,"A short or long message in an InfoBar",{
                    let message = if s.message_size==0 {"Essential app message."} else {MESSAGE};
                    let bar = v.info("sample-info-length",message);
                    if s.info_action==0 { bar } else {
                        bar.action(v.button("sample-info-action",if s.info_action==1 {"Action"} else {"Learn more"})
                            .variant(if s.info_action==1 {ButtonVariant::Standard} else {ButtonVariant::Subtle})
                            .on_click(click(cx,|s|s.info_open[1]=false)))
                    }
                },
                row().child(v.combo("sample-info-message-options","Message Length",["Short","Long"],Some(s.message_size))
                    .on_selection_changed(event(cx,|s,i|s.message_size=i)))
                    .child(v.combo("sample-info-action-options","Action Button",["None","Button","Hyperlink"],Some(s.info_action))
                    .on_selection_changed(event(cx,|s,i|s.info_action=i)))))
            .child(info_section(&v,s,2,"An InfoBar configured for display",v.info("sample-info-display",MESSAGE).icon_visible(s.info_icon),
                row().child(v.checkbox("sample-info-icon","Is Icon Visible",s.info_icon).on_state_changed(event(cx,|s,v|s.info_icon=v==CheckState::Checked)))
                     .child(v.checkbox("sample-info-closable","Is Closable",s.info_closable).on_state_changed(event(cx,|s,v|s.info_closable=v==CheckState::Checked))))),
        Page::ContentDialog => {
            let mut content=column();
            for (i,(heading,label)) in [("A dialog with a default action","Show dialog"),("A dialog without a default action","Show dialog without a default action")].into_iter().enumerate() {
                content=content.child(example(light,heading,row()
                    .child(v.button(("sample-dialog",i),label).on_click(click(cx,move|s|s.dialog=Some(i))))
                    .when_some(s.dialog_result[i],|el,result|el.child(match (i,result) {
                        (0,DialogAction::Primary) => "User saved their work.",
                        (0,DialogAction::Secondary) => "User did not save their work.",
                        (1,DialogAction::Primary) => "User replaced the file.",
                        (1,DialogAction::Secondary) => "User kept the file.",
                        _ => "User cancelled the dialog.",
                    }))));
            }
            content.when_some(s.dialog,|el,i|{
                let callback=event(cx,move|s,result|{s.dialog=None;s.dialog_result[i]=Some(result)});
                let dialog=ContentDialog::new(("stock-content-dialog",i),if i==0 {"Save your work?"} else {"Replace file?"},
                    div().w(px(300.)).child("Your changes might be lost."),callback)
                    .labels(if i==0 {"Save"} else {"Replace"},"Cancel")
                    .secondary_label(if i==0 {"Don't Save"} else {"Keep"})
                    .light_theme(light);
                el.child(if i==0 {dialog.default_button(DialogAction::Primary)} else {dialog})
            })
        }
        Page::ListView => {
            let list = |id, selection| {
                let mut list = ListView::new(id, "Contacts",
                    CONTACTS.into_iter().enumerate().map(|(i,(name,_))|MenuFlyoutItem::new(i,name)),
                    event(cx,move |s,i|if selection && s.list_selection_mode!=0 {s.list_selected=Some(i)}))
                    .selected(selection.then_some(s.list_selected).flatten())
                    .max_height(px(400.)).theme(light,accent);
                if selection {
                    for (i,(_,company)) in CONTACTS.into_iter().enumerate() {
                        list = list.leading(i,div().size(px(24.)).rounded_full().bg(rgba(if light {0x00000060} else {0xffffff60})))
                            .trailing_label(i,company);
                    }
                }
                div().w(px(if selection {400.} else {350.})).max_w_full()
                    .border_1().border_color(rgba(if light {0x00000039} else {0xffffff2e})).child(list)
            };
            column().child(example(light,"A basic ListView",column()
                .child("A basic ListView bound to a source of contact names.")
                .child(list("sample-list-basic",false))))
                .child(example(light,"ListView selection",column()
                    .child(v.combo("sample-list-mode","SelectionMode",["None","Single"],Some(s.list_selection_mode))
                       .on_selection_changed(event(cx,|s,i|{s.list_selection_mode=i;s.list_selected=None;})))
                    .child(list("sample-list-selection",true))))
        }
        Page::DropDownButton => {
            let email_actions = ["Send", "Reply", "Reply All"];
            let button_theme = (if light {
                ButtonTheme::light()
            } else {
                ButtonTheme::dark()
            })
            .with_accent(accent);
            column()
                .child(example(
                    light,
                    "Simple DropDownButton",
                    row()
                        .child(
                            DropDownButton::new(
                                "sample-dropdown-simple",
                                "Email",
                                email_actions
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, label)| MenuFlyoutItem::new(i, label)),
                                event(cx, |s, i| s.dropdown_action[0] = Some(i)),
                            )
                            .light_theme(light)
                            .theme(button_theme),
                        )
                        .when_some(s.dropdown_action[0], |el, i| {
                            el.child(format!("Selected: {}", email_actions[i]))
                        }),
                ))
                .child(example(
                    light,
                    "DropDownButton with icon",
                    row()
                        .child(
                            DropDownButton::new(
                                "sample-dropdown-icon",
                                "",
                                [
                                    MenuFlyoutItem::new(0, "Send").icon('\u{e725}'),
                                    MenuFlyoutItem::new(1, "Reply").icon('\u{e8ca}'),
                                    MenuFlyoutItem::new(2, "Reply All").icon('\u{e8c2}'),
                                ],
                                event(cx, |s, i| s.dropdown_action[1] = Some(i)),
                            )
                            .aria_label("Email")
                            .icon(microsoft_icon("\u{e715}"))
                            .light_theme(light)
                            .theme(button_theme),
                        )
                        .when_some(s.dropdown_action[1], |el, i| {
                            el.child(format!("Selected: {}", email_actions[i]))
                        }),
                ))
        }
        Page::MenuFlyout => {
            let edit_labels = ["Share", "Copy", "Delete", "Rename", "Select"];
            let orientations = ["Landscape", "Portrait"];
            let icon_sizes = ["Small icons", "Medium icons", "Large icons"];
            let sort_button = v
                .button("sample-menu-sort-btn", "")
                .variant(ButtonVariant::Subtle)
                .icon(microsoft_icon("\u{e8cb}"))
                .customize(move |el| {
                    el.w(px(40.))
                        .h(px(36.))
                        .px_0()
                        .aria_label("Sort")
                        .tooltip(move |_, cx| {
                            cx.new(|_| FluentTooltip::new("Sort", light)).into()
                        })
                });
            column()
                .child(example(
                    light,
                    "A MenuFlyout on an AppBarButton",
                    row()
                        .child(
                            MenuFlyout::new(
                                "sample-menu-sort",
                                "Sort",
                                SORTS
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, name)| MenuFlyoutItem::new(i, name)),
                                event(cx, |s, i| s.sort = Some(i)),
                            )
                            .button(sort_button)
                            .light_theme(light),
                        )
                        .when_some(s.sort, |el, i| {
                            el.child(format!(
                                "Sort by: {}",
                                SORTS[i].trim_start_matches("By ")
                            ))
                        }),
                ))
                .child(example(
                    light,
                    "MenuFlyout with ToggleMenuFlyoutItems and a MenuFlyoutSeparator",
                    row()
                        .child(
                            MenuFlyout::new(
                                "sample-menu-options",
                                "Options",
                                [
                                    MenuFlyoutItem::new(0, "Reset"),
                                    MenuFlyoutItem::Separator,
                                    MenuFlyoutItem::toggle(1, "Repeat", s.menu_repeat),
                                    MenuFlyoutItem::toggle(2, "Shuffle", s.menu_shuffle),
                                ],
                                event(cx, |s, i| match i {
                                    0 => {
                                        s.menu_repeat = true;
                                        s.menu_shuffle = true;
                                    }
                                    1 => s.menu_repeat = !s.menu_repeat,
                                    _ => s.menu_shuffle = !s.menu_shuffle,
                                }),
                            )
                            .light_theme(light),
                        )
                        .child(format!(
                            "Repeat: {} · Shuffle: {}",
                            if s.menu_repeat { "On" } else { "Off" },
                            if s.menu_shuffle { "On" } else { "Off" }
                        )),
                ))
                .child(example(
                    light,
                    "MenuFlyout with cascading menus",
                    row()
                        .child(
                            MenuFlyout::new(
                                "sample-menu-cascading",
                                "File Options",
                                [
                                    MenuFlyoutItem::new(10, "Open"),
                                    MenuFlyoutItem::sub_menu(
                                        "Send to",
                                        [
                                            MenuFlyoutItem::new(11, "Bluetooth"),
                                            MenuFlyoutItem::new(12, "Desktop (shortcut)"),
                                            MenuFlyoutItem::sub_menu(
                                                "Compressed file",
                                                [
                                                    MenuFlyoutItem::new(13, "Compress and email"),
                                                    MenuFlyoutItem::new(14, "Compress to .7z"),
                                                    MenuFlyoutItem::new(15, "Compress to .zip"),
                                                ],
                                            ),
                                        ],
                                    ),
                                ],
                                event(cx, |s, i| s.menu_action = Some(i)),
                            )
                            .light_theme(light),
                        )
                        .when_some(
                            s.menu_action.and_then(|i| match i {
                                10 => Some("Open"),
                                11 => Some("Bluetooth"),
                                12 => Some("Desktop (shortcut)"),
                                13 => Some("Compress and email"),
                                14 => Some("Compress to .7z"),
                                15 => Some("Compress to .zip"),
                                _ => None,
                            }),
                            |el, action| el.child(format!("Selected: {action}")),
                        ),
                ))
                .child(example(
                    light,
                    "MenuFlyout with icons",
                    row()
                        .child(
                            MenuFlyout::new(
                                "sample-menu-icons",
                                "Edit Options",
                                [
                                    MenuFlyoutItem::new(0, "Share").icon('\u{e72d}'),
                                    MenuFlyoutItem::new(1, "Copy").icon('\u{e8c8}'),
                                    MenuFlyoutItem::new(2, "Delete").icon('\u{e74d}'),
                                    MenuFlyoutItem::Separator,
                                    MenuFlyoutItem::new(3, "Rename"),
                                    MenuFlyoutItem::new(4, "Select"),
                                ],
                                event(cx, |s, i| s.menu_action = Some(i)),
                            )
                            .light_theme(light),
                        )
                        .when_some(s.menu_action, |el, i| {
                            el.child(format!("Clicked: {}", edit_labels[i]))
                        }),
                ))
                .child(example(
                    light,
                    "MenuFlyout with icons and keyboard accelerators",
                    row()
                        .child(
                            MenuFlyout::new(
                                "sample-menu-accel",
                                "Edit Options",
                                [
                                    MenuFlyoutItem::new(0, "Share")
                                        .icon('\u{e72d}')
                                        .accelerator("Ctrl+S"),
                                    MenuFlyoutItem::new(1, "Copy")
                                        .icon('\u{e8c8}')
                                        .accelerator("Ctrl+C"),
                                    MenuFlyoutItem::new(2, "Delete")
                                        .icon('\u{e74d}')
                                        .accelerator("Delete"),
                                    MenuFlyoutItem::Separator,
                                    MenuFlyoutItem::new(3, "Rename"),
                                    MenuFlyoutItem::new(4, "Select"),
                                ],
                                event(cx, |s, i| s.menu_accel_action = Some(i)),
                            )
                            .light_theme(light),
                        )
                        .when_some(s.menu_accel_action, |el, i| {
                            el.child(format!("Clicked: {}", edit_labels[i]))
                        }),
                ))
                .child(example(
                    light,
                    "MenuFlyout with RadioMenuFlyoutItems",
                    row()
                        .child(
                            MenuFlyout::new(
                                "sample-menu-radio",
                                "Options",
                                [
                                    MenuFlyoutItem::radio(0, "Landscape", s.menu_orientation == 0),
                                    MenuFlyoutItem::radio(1, "Portrait", s.menu_orientation == 1),
                                    MenuFlyoutItem::Separator,
                                    MenuFlyoutItem::radio(2, "Small icons", s.menu_icon_size == 0),
                                    MenuFlyoutItem::radio(3, "Medium icons", s.menu_icon_size == 1),
                                    MenuFlyoutItem::radio(4, "Large icons", s.menu_icon_size == 2),
                                ],
                                event(cx, |s, i| match i {
                                    0 | 1 => s.menu_orientation = i,
                                    2..=4 => s.menu_icon_size = i - 2,
                                    _ => {}
                                }),
                            )
                            .light_theme(light),
                        )
                        .child(format!(
                            "{} · {}",
                            orientations[s.menu_orientation], icon_sizes[s.menu_icon_size]
                        )),
                ))
                .child(example(
                    light,
                    "A context menu",
                    MenuFlyout::new(
                        "sample-menu-context",
                        "Edit Options",
                        [
                            MenuFlyoutItem::new(0, "Copy").icon('\u{e8c8}'),
                            MenuFlyoutItem::new(1, "Delete").icon('\u{e74d}'),
                        ],
                        event(cx, |s, i| s.menu_action = Some(i + 1)),
                    )
                    .context_trigger(div().child("Right-click or press Shift+F10"))
                    .light_theme(light),
                ))
        }
        Page::TextBox => column().children([
            "A simple TextBox", "A TextBox with a header and placeholder", "A read-only TextBox",
        ].into_iter().zip(s.text_fields.iter().cloned()).map(|(heading,field)|{
            example(light,heading,div().w(px(360.)).max_w_full().child(field))
        })),
        Page::TitleBar => column().child(title_bar_example(&v, s)),
        Page::NavigationView => column()
            .child(navigation_example(&v, s, false))
            .child(navigation_example(&v, s, true)),
        _=>return None,
    };
    Some(out.into_any_element())
}

fn navigation_example(v: &Visual<'_, '_>, s: &DemoState, top: bool) -> Div {
    let Visual { light, cx, .. } = *v;
    let index = usize::from(top);
    let theme = if light {
        NavigationTheme::light()
    } else {
        NavigationTheme::dark()
    };
    let items = ["\u{e768}", "\u{e74e}", "\u{e72c}", "\u{e896}"]
        .into_iter()
        .enumerate()
        .map(|(i, icon)| {
            let item = NavigationViewItem::new(i, format!("Menu Item{}", i + 1));
            if top {
                item
            } else {
                item.icon(microsoft_icon(icon))
            }
        });
    let change = event(cx, move |s, i| s.navigation_selected[index] = Some(i));
    let nav = NavigationView::new(
        if top {
            "native-top-sample"
        } else {
            "native-left-sample"
        },
        div()
            .p(px(16.))
            .child("This is Header Text")
            .when_some(s.navigation_selected[index], |content, i| {
                content.child(div().mt(px(12.)).child(format!("Sample Page {}", i + 1)))
            }),
    )
    .display_mode(if top {
        PaneDisplayMode::Top
    } else {
        PaneDisplayMode::Left
    })
    .theme(theme)
    .fluent_item_colors(light)
    .menu_items(items)
    .selected(s.navigation_selected[index])
    .on_item_invoked(move |i, window, cx| change(i, window, cx));
    example(
        light,
        if top {
            "NavigationView with a top pane"
        } else {
            "NavigationView with a left pane"
        },
        div().w_full().h(px(460.)).child(nav),
    )
}

fn title_bar_example(v: &Visual<'_, '_>, s: &DemoState) -> Div {
    let Visual { light, accent, cx } = *v;
    let bar = TitleBar::new(s.title_bar_fields[0].read(cx).text().to_owned())
        .subtitle(s.title_bar_fields[1].read(cx).text().to_owned())
        .icon(microsoft_icon("\u{e8a9}"))
        .is_back_button_visible(s.title_bar_back)
        .is_pane_toggle_button_visible(s.title_bar_pane)
        .right_header(
            div()
                .size(px(30.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.))
                .bg(rgba(if light { 0x00000016 } else { 0xffffff19 }))
                .child("JD"),
        )
        .content(
            div()
                .w_full()
                .max_w(px(580.))
                .child(s.title_bar_fields[2].clone()),
        )
        .theme(if light {
            NavigationTheme::light()
        } else {
            NavigationTheme::dark()
        });
    example(
        light,
        "TitleBar configuration",
        div()
            .flex()
            .flex_wrap()
            .gap(px(16.))
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w(px(200.))
                    .border_1()
                    .rounded(px(8.))
                    .border_color(rgba(if light { 0x00000019 } else { 0xffffff19 }))
                    .child(bar),
            )
            .child(
                div()
                    .w(px(240.))
                    .max_w_full()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(s.title_bar_fields[0].clone())
                    .child(s.title_bar_fields[1].clone())
                    .child(
                        ToggleSwitch::new("title-bar-show-back", "IsBackButtonVisible")
                            .light_theme(light)
                            .with_accent(accent)
                            .on(s.title_bar_back)
                            .on_changed(event(cx, |s, on| s.title_bar_back = on)),
                    )
                    .child(
                        ToggleSwitch::new("title-bar-show-pane", "IsPaneToggleButtonVisible")
                            .light_theme(light)
                            .with_accent(accent)
                            .on(s.title_bar_pane)
                            .on_changed(event(cx, |s, on| s.title_bar_pane = on)),
                    ),
            ),
    )
}
