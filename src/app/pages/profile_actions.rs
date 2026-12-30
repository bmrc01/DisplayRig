use crate::app::{Command, DiscardAction, DisplayPanel, Theme};
use crate::profiles::Profiles;
use fluent_gpui::{ContentDialog, DialogAction};
use gpui::{Context, Div, ElementId, PathPromptOptions, div, prelude::*, px};

impl DisplayPanel {
    fn change_profiles(
        &mut self,
        change: impl FnOnce(&mut Profiles) -> anyhow::Result<String> + Send + 'static,
        event: Option<&'static str>,
        cx: &mut Context<Self>,
    ) {
        self.work(
            tr!("updating_profiles"),
            move || {
                let mut profiles = Profiles::load()?;
                let message = change(&mut profiles)?;
                profiles.save()?;
                Ok((profiles, message))
            },
            move |panel, (profiles, message), _| {
                if let Some(event) = event {
                    crate::analytics::capture(
                        event,
                        [("profile_count", profiles.entries.len().into())],
                    );
                }
                panel.profiles = Some(profiles);
                panel.sync_shortcuts();
                panel.status = message;
            },
            cx,
        );
    }

    pub(super) fn transfer_profiles(&mut self, import: bool, cx: &mut Context<Self>) {
        let directory = std::env::var_os("USERPROFILE")
            .map(std::path::PathBuf::from)
            .unwrap_or_default();
        let choose: std::pin::Pin<
            Box<dyn Future<Output = anyhow::Result<Option<std::path::PathBuf>>>>,
        > = if import {
            let paths = cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some(tr!("import_layouts").into()),
            });
            Box::pin(async move { Ok(paths.await??.and_then(|mut paths| paths.pop())) })
        } else {
            let path = cx.prompt_for_new_path(&directory, Some(tr!("layouts_file")));
            Box::pin(async move { path.await? })
        };
        cx.spawn(async move |panel, cx| {
            let result = choose.await;
            let _ = panel.update(cx, |panel, cx| {
                match result {
                    Ok(None) => return,
                    Err(error) => panel.report_error(error),
                    Ok(Some(_)) if panel.busy || panel.switching => {
                        panel.report_error(anyhow::anyhow!(tr!("wait")))
                    }
                    Ok(Some(path)) if import => panel.change_profiles(
                        move |profiles| {
                            let count = profiles.import(&path)?;
                            Ok(if count == 1 {
                                tr!("imported_one").into()
                            } else {
                                tr!("imported_count", count = count)
                            })
                        },
                        Some("profiles_imported"),
                        cx,
                    ),
                    Ok(Some(path)) => panel.work(
                        tr!("exporting"),
                        move || Profiles::load()?.export(&path),
                        |panel, _, _| {
                            let count = panel.profiles.as_ref().map_or(0, |p| p.entries.len());
                            crate::analytics::capture(
                                "profiles_exported",
                                [("profile_count", count.into())],
                            );
                            panel.status = tr!("exported").into()
                        },
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn profile_menu(
        &self,
        name: &str,
        index: usize,
        theme: Theme,
        cx: &Context<Self>,
        build: impl FnOnce(fluent_gpui::Button) -> Div + 'static,
    ) -> fluent_gpui::MenuFlyout {
        use fluent_gpui::{MenuFlyout, MenuFlyoutItem as Item};
        let enabled = !self.busy && !self.switching;
        let len = self.profiles.as_ref().map_or(0, |p| p.entries.len());
        let command = |id, label, glyph, allowed| {
            let item = Item::new(id, label).icon(glyph);
            if enabled && allowed {
                item
            } else {
                item.disabled()
            }
        };
        let items = [
            command(0, tr!("edit"), '\u{e70f}', true),
            command(1, tr!("duplicate"), '\u{e8c8}', true),
            Item::Separator,
            command(2, tr!("move_up"), '\u{e74a}', index > 0),
            command(3, tr!("move_down"), '\u{e74b}', index + 1 < len),
            Item::Separator,
            command(4, tr!("delete_menu"), '\u{e74d}', true),
        ];
        let owner = cx.entity().downgrade();
        let name = name.to_owned();
        let id = ElementId::from(name.clone());
        let label = tr!("options_for", name = name);
        let button = fluent_gpui::Button::new((id.clone(), "more"), "")
            .theme(theme.button_theme())
            .variant(fluent_gpui::ButtonVariant::Subtle)
            .enabled(enabled)
            .icon(crate::app::theme::icon("\u{e712}", 16.))
            .customize(move |el| {
                el.w(px(32.))
                    .px_0()
                    .aria_label(label)
                    .tooltip(move |_, cx| {
                        cx.new(|_| {
                            fluent_gpui::FluentTooltip::new(tr!("more_options"), theme.light)
                        })
                        .into()
                    })
            });
        MenuFlyout::new(
            (id, "profile-menu"),
            tr!("actions_for", name = name),
            items,
            move |action, _, cx| {
                let name = name.clone();
                let _ = owner.update(cx, |panel, cx| {
                    if panel.busy || panel.switching || panel.editor.is_some() {
                        return;
                    }
                    match action {
                        0 => panel.open_editor(Some(name), cx),
                        1 => panel.change_profiles(
                            move |p| {
                                let layout = p
                                    .entries
                                    .get(&name)
                                    .ok_or_else(|| anyhow::anyhow!(tr!("missing_profile")))?
                                    .clone();
                                p.add_copy(&name, layout)?;
                                Ok(tr!("duplicated").into())
                            },
                            None,
                            cx,
                        ),
                        2 | 3 => panel.change_profiles(
                            move |p| {
                                p.move_by(&name, if action == 2 { -1 } else { 1 })?;
                                Ok(String::new())
                            },
                            None,
                            cx,
                        ),
                        4 => {
                            panel.dismiss_transient_overlays();
                            panel.delete_profile = Some(name);
                            cx.notify();
                        }
                        _ => {}
                    }
                });
            },
        )
        .placement(fluent_gpui::FlyoutPlacementMode::Top)
        .context_with_button(button, build)
        .light_theme(theme.light)
    }

    pub(in crate::app) fn cancel_editor(&mut self, action: DiscardAction, cx: &mut Context<Self>) {
        self.dismiss_transient_overlays();
        if self
            .editor
            .as_ref()
            .is_some_and(|e| e.dirty(self.profiles.as_ref()))
        {
            self.discard_editor = Some(action);
        } else {
            self.editor = None;
            self.status.clear();
        }
        cx.notify();
    }

    pub(in crate::app) fn profile_action_dialog(
        &self,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<ContentDialog> {
        let (title, body, label) = if let Some(name) = &self.delete_profile {
            (
                tr!("delete_prompt"),
                tr!("delete_detail", name = name),
                tr!("delete"),
            )
        } else {
            self.discard_editor.as_ref()?;
            (
                tr!("discard_prompt"),
                tr!("discard_detail").into(),
                tr!("discard"),
            )
        };
        let owner = cx.entity().downgrade();
        Some(
            ContentDialog::new(
                "profile-action",
                title,
                div().w(gpui::px(320.)).child(body),
                move |action, window, cx| {
                    let _ = owner.update(cx, |panel, cx| {
                        let delete = panel.delete_profile.take();
                        let discard = panel.discard_editor.take();
                        if action == DialogAction::Primary {
                            if let Some(name) = delete {
                                panel.change_profiles(
                                    move |p| {
                                        p.delete(&name)?;
                                        Ok(tr!("deleted").into())
                                    },
                                    Some("profile_deleted"),
                                    cx,
                                );
                            } else if let Some(close) = discard {
                                panel.editor = None;
                                panel.status.clear();
                                match close {
                                    DiscardAction::Cancel => (),
                                    DiscardAction::Close => {
                                        if panel.request_close(cx) {
                                            window.remove_window();
                                        }
                                    }
                                    DiscardAction::Quit(send) => {
                                        let _ = send.try_send(Command::Quit);
                                    }
                                }
                            }
                        }
                        cx.notify();
                    });
                },
            )
            .labels(label, tr!("cancel"))
            .default_button(DialogAction::Close)
            .button_theme(theme.button_theme())
            .light_theme(theme.light),
        )
    }
}
