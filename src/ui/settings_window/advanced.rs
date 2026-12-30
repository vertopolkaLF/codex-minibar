//! Advanced: game mode, rendering, settings import/export, clearing Usage data,
//! factory reset.

use gpui::{
    AnyElement, Context, IntoElement, ParentElement, PathPromptOptions, SharedString, Styled, div,
    px,
};

use super::Host;
use super::window::SettingsWindow;
use crate::providers::worker::UsageAction;
use crate::settings::choice::Choice;
use crate::settings::{GameMode, Settings};
use crate::ui::gui::fx;
use crate::ui::gui::kit::{self, Button, Kit, Row};

fn action_row(
    k: &Kit,
    id: &str,
    icon: &str,
    title: &str,
    description: &str,
    button: Button,
) -> AnyElement {
    Row::new(format!("row-{id}"), title.to_owned())
        .icon(kit::row_icon(k, icon))
        .description(k, description.to_owned())
        .trailing(button.render(k))
        .render(k)
}

impl SettingsWindow {
    pub(super) fn advanced_page(&mut self, k: &mut Kit, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let backup = kit::card_of(k, |k| {
            vec![
                action_row(
                    k,
                    "advanced-export",
                    "upload-simple-fill",
                    crate::i18n::tr("export-settings"),
                    crate::i18n::tr(if cfg!(windows) {
                        "save-every-setting-to-a-toml-file-saved-keys-stay-in-windows-user"
                    } else {
                        "linux-save-every-setting-to-a-toml-file-saved-keys-stay-in-windows-user"
                    }),
                    Button::new("advanced-export", crate::i18n::tr("export"))
                        .on_click(Self::h(cx, |this, (), _, cx| this.export_settings(cx))),
                ),
                action_row(
                    k,
                    "advanced-import",
                    "download-simple-fill",
                    crate::i18n::tr("import-settings"),
                    crate::i18n::tr("replace-the-current-settings-with-a-previously-exported-file"),
                    Button::new("advanced-import", crate::i18n::tr("import"))
                        .on_click(Self::h(cx, |this, (), _, cx| this.import_settings(cx))),
                ),
            ]
        });
        let data = kit::card_of(k, |k| {
            vec![
                action_row(
                    k,
                    "advanced-clear",
                    "broom-fill",
                    crate::i18n::tr("clear-usage-data"),
                    crate::i18n::tr(
                        "delete-the-collected-usage-history-it-is-rebuilt-from-local-provi",
                    ),
                    Button::new("advanced-clear", crate::i18n::tr("clear"))
                        .disabled(self.clearing_usage)
                        .on_click(Self::h(cx, |this, (), _, cx| this.clear_usage_data(cx))),
                ),
                action_row(
                    k,
                    "advanced-reset",
                    "arrow-counter-clockwise-bold",
                    crate::i18n::tr("reset-all-settings"),
                    crate::i18n::tr("restore-every-default-and-start-the-welcome-flow-again"),
                    Button::new("advanced-reset", crate::i18n::tr("reset"))
                        .danger()
                        .on_click(Self::h(cx, |this, (), _, cx| {
                            this.confirm_reset = true;
                            cx.notify();
                        })),
                ),
            ]
        });
        let software_rendering = self.settings.software_rendering;
        let rendering = kit::card_of(k, |k| {
            vec![kit::toggle_row(
                k,
                "advanced-software-rendering",
                crate::i18n::tr("software-rendering"),
                Some(crate::i18n::tr("software-rendering-description").into()),
                software_rendering,
                Self::h(cx, |this, value: bool, _, cx| {
                    #[cfg(windows)]
                    gpui_renderer_d3d11::set_software_rendering(value);
                    this.edit(cx, move |settings| settings.software_rendering = value)
                }),
            )]
        });
        let game_mode = self.settings.game_mode;
        let games = kit::collapsible(
            k,
            fx::key("advanced-game-mode-games"),
            game_mode == GameMode::Automatic,
            |k| {
                div()
                    .pt(px(8.0))
                    .child(self.games_card(k, cx))
                    .into_any_element()
            },
        );
        let performance = kit::card_of(k, |k| {
            vec![kit::dropdown_row(
                k,
                "advanced-game-mode",
                crate::i18n::tr("game-mode"),
                Some(crate::i18n::tr(if cfg!(windows) {
                    "game-mode-description"
                } else {
                    "linux-game-mode-description"
                })),
                GameMode::ALL
                    .iter()
                    .map(|mode| SharedString::from(mode.label()))
                    .collect(),
                game_mode.index(),
                false,
                Self::h(cx, |this, index: usize, _, cx| {
                    let mode = GameMode::from_index(index);
                    this.edit(cx, move |settings| settings.game_mode = mode)
                }),
            )]
        });
        let mut page = vec![
            kit::section_heading(k, crate::i18n::tr("performance")),
            performance,
        ];
        page.extend(games);
        // Software rendering selects WARP, which only exists on Windows.
        if cfg!(windows) {
            page.extend([
                kit::section_heading(k, crate::i18n::tr("rendering")),
                rendering,
            ]);
        }
        page.extend([
            kit::section_heading(k, crate::i18n::tr("backup")),
            backup,
            kit::section_heading(k, crate::i18n::tr("data")),
            data,
        ]);
        page
    }

    /// Programs Automatic game mode treats (or never treats) as games beyond
    /// the ones it recognizes on its own.
    fn games_card(&mut self, k: &mut Kit, cx: &mut Context<Self>) -> AnyElement {
        let entries = self
            .settings
            .game_mode_games
            .iter()
            .map(|path| (path.clone(), false))
            .chain(
                self.settings
                    .game_mode_ignored
                    .iter()
                    .map(|path| (path.clone(), true)),
            )
            .collect::<Vec<_>>();
        kit::card_of(k, |k| {
            let mut rows = vec![action_row(
                k,
                "advanced-add-game",
                "game-controller-fill",
                crate::i18n::tr("add-a-game"),
                if cfg!(windows) {
                    crate::i18n::tr("add-a-game-description")
                } else {
                    crate::i18n::tr("linux-add-a-game-description")
                },
                Button::new("advanced-add-game", crate::i18n::tr("add"))
                    .on_click(Self::h(cx, |this, (), _, cx| this.add_game(cx))),
            )];
            for (path, ignored) in entries {
                let key = crate::app::game_mode::path_key(&path);
                let id = format!(
                    "advanced-game-{}-{}",
                    if ignored { "ignored" } else { "added" },
                    kit::hover_key(&key)
                );
                let description = if ignored {
                    crate::i18n::format("never-a-game-path", &[("path", path.clone())])
                } else {
                    path.clone()
                };
                let remove = Self::h(cx, move |this, (), _, cx| {
                    let key = key.clone();
                    this.edit(cx, move |settings| {
                        let list = if ignored {
                            &mut settings.game_mode_ignored
                        } else {
                            &mut settings.game_mode_games
                        };
                        list.retain(|entry| crate::app::game_mode::path_key(entry) != key);
                    })
                });
                let row = Row::new(format!("row-{id}"), crate::app::game_mode::file_stem(&path))
                    .icon(kit::row_icon(
                        k,
                        if ignored {
                            "prohibit-fill"
                        } else {
                            "game-controller-fill"
                        },
                    ))
                    .description(k, description)
                    .trailing(
                        Button::icon_only(format!("{id}-remove"), "trash-fill")
                            .danger()
                            .ghost()
                            .tooltip(crate::i18n::tr("remove"))
                            .on_click(remove)
                            .render(k),
                    )
                    .render(k);
                rows.push(kit::appear(k, format!("{id}-appear"), row));
            }
            rows
        })
    }

    /// Picks an executable and treats it as a game from now on.
    fn add_game(&mut self, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(crate::i18n::tr("add").into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = prompt.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let path = path.to_string_lossy().into_owned();
            let key = crate::app::game_mode::path_key(&path);
            let _ = this.update(cx, |this, cx| {
                this.edit(cx, move |settings| {
                    settings
                        .game_mode_ignored
                        .retain(|entry| crate::app::game_mode::path_key(entry) != key);
                    if !settings
                        .game_mode_games
                        .iter()
                        .any(|entry| crate::app::game_mode::path_key(entry) == key)
                    {
                        settings.game_mode_games.push(path.clone());
                    }
                })
            });
        })
        .detach();
    }

    fn clear_usage_data(&mut self, cx: &mut Context<Self>) {
        if self.clearing_usage {
            return;
        }
        let (reply, outcome) = futures::channel::oneshot::channel();
        let _ = self
            .state
            .usage_actions_tx
            .send(UsageAction::ClearData(reply));
        self.clearing_usage = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let outcome = outcome.await;
            let _ = this.update(cx, |this, cx| {
                this.clearing_usage = false;
                let error = match outcome {
                    Ok(Ok(())) => {
                        this.show_notice(crate::i18n::tr("usage-data-cleared"), cx);
                        return;
                    }
                    Ok(Err(error)) => error,
                    Err(_) => crate::i18n::tr("the-background-worker-is-unavailable").to_owned(),
                };
                this.show_notice_with_severity(
                    kit::Severity::Critical,
                    crate::i18n::format("could-not-clear-usage-data-error", &[("error", error)]),
                    cx,
                );
            });
        })
        .detach();
    }

    fn export_settings(&mut self, cx: &mut Context<Self>) {
        let directory = directories::UserDirs::new()
            .and_then(|dirs| dirs.document_dir().map(|dir| dir.to_path_buf()))
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_default();
        let prompt = cx.prompt_for_new_path(&directory, Some("codex-minibar-settings.toml"));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = prompt.await else {
                return;
            };
            let Ok(settings) = this.update(cx, |this, _| this.settings.clone()) else {
                return;
            };
            let result = cx
                .background_executor()
                .spawn(async move { settings.save(&path) })
                .await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(()) => this.show_notice(crate::i18n::tr("settings-exported"), cx),
                Err(error) => {
                    eprintln!("failed to export settings: {error:#}");
                    crate::surfaces::notifications::show_error(
                        crate::i18n::tr("settings-export-failed"),
                        &format!("{error:#}"),
                    );
                }
            });
        })
        .detach();
    }

    fn import_settings(&mut self, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(crate::i18n::tr("import").into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = prompt.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            // Read-only decode of the chosen file, then commit through the
            // serial writer; neither step runs on the UI thread.
            let result = cx
                .background_executor()
                .spawn(async move {
                    let settings = Settings::read(&path)?;
                    let replacement = settings.clone();
                    crate::settings::store::update_blocking(move |current| {
                        *current = replacement;
                        Ok(())
                    })?;
                    anyhow::Ok(settings)
                })
                .await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(settings) => {
                    this.settings = settings;
                    this.show_notice(crate::i18n::tr("settings-imported"), cx);
                }
                Err(error) => {
                    eprintln!("failed to import settings: {error:#}");
                    crate::surfaces::notifications::show_error(
                        crate::i18n::tr("settings-import-failed"),
                        &format!("{error:#}"),
                    );
                }
            });
        })
        .detach();
    }

    pub(super) fn reset_confirm_overlay(
        &mut self,
        k: &mut Kit,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let ((), phase) = self
            .overlays
            .reset
            .track(k, self.confirm_reset.then_some(()))?;
        let cancel = Self::h(cx, |this, (), _, cx| {
            this.confirm_reset = false;
            cx.notify();
        });
        let reset = Self::h(cx, |this, (), window, cx| {
            this.confirm_reset = false;
            let outcome = crate::settings::store::queue_fallible(|current| {
                *current = Settings::default();
                Ok(())
            });
            cx.spawn_in(window, async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { crate::settings::store::wait(outcome) })
                    .await;
                let _ = this.update_in(cx, |_, window, cx| {
                    match result {
                        Ok(()) => {
                            // Resetting returns to the same first-launch path as a
                            // new install; onboarding replaces this window.
                            window.remove_window();
                            super::window_closed(false);
                            super::open_onboarding();
                        }
                        Err(error) => {
                            eprintln!("failed to reset settings: {error:#}");
                            crate::surfaces::notifications::show_error(
                                crate::i18n::tr("settings-reset-failed"),
                                &format!("{error:#}"),
                            );
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
            cx.notify();
        });
        Some(kit::dialog(
            k,
            "reset",
            phase,
            420.0,
            vec![
                kit::dialog_title(k, crate::i18n::tr("reset-all-settings-bbfe66")),
                kit::caption(
                    k,
                    crate::i18n::tr(
                        "every-setting-returns-to-its-default-and-the-welcome-flow-opens-a",
                    ),
                ),
            ],
            vec![
                Button::new("reset-cancel", crate::i18n::tr("cancel"))
                    .full_width()
                    .on_click(cancel.clone())
                    .render(k),
                Button::new("reset-confirm", crate::i18n::tr("reset"))
                    .accent()
                    .full_width()
                    .on_click(reset)
                    .render(k),
            ],
            Some(cancel),
        ))
    }
}
