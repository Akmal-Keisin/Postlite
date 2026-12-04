use super::{Rail, Workbench, name, val};
use crate::appearance::{icon, mono};
use gpui::{
    AppContext, Context, InteractiveElement, IntoElement, ParentElement, PathPromptOptions,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use gpui_component::{
    Sizable, StyledExt, WindowExt,
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    dialog::DialogButtonProps,
    h_flex,
    input::{Input, InputState},
    v_flex,
};
use serde_json::{Value, json};
use std::path::Path;

use crate::{postman, workspace::Workspace, workspace_edit};

#[derive(Clone)]
pub(super) enum NameAction {
    Workspace,
    WorkspaceRename(String),
    Collection,
    Environment,
    Folder(String),
    Rename(String),
    Variable {
        environment: String,
        index: usize,
        field: &'static str,
    },
}

impl Workbench {
    pub(super) fn ask_name(
        &mut self,
        title: &'static str,
        action: NameAction,
        initial: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let masked = if let NameAction::Variable {
            environment,
            index,
            field: "value",
        } = &action
        {
            self.variable_resource(environment)
                .is_some_and(|node| node["variables"][*index]["secret"] == true)
        } else {
            false
        };
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(title)
                .masked(masked)
        });
        input.update(cx, |state, cx| {
            state.set_value(initial.to_owned(), window, cx)
        });
        let dialog_input = input.clone();
        let workbench = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, _| {
            let state = dialog_input.clone();
            let view = workbench.clone();
            let action = action.clone();
            dialog
                .title(title)
                .confirm()
                .child(Input::new(&dialog_input))
                .on_ok(move |_, window, cx| {
                    let value = state.read(cx).value().to_string();
                    let value = if matches!(action, NameAction::Variable { field: "value", .. }) {
                        value.as_str()
                    } else {
                        value.trim()
                    };
                    if value.is_empty() && !matches!(action, NameAction::Variable { .. }) {
                        return false;
                    }
                    view.update(cx, |this, cx| this.named(action.clone(), value, window, cx))
                        .is_ok()
                })
        });
        input.update(cx, |state, cx| state.focus(window, cx));
    }

    fn named(
        &mut self,
        action: NameAction,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            NameAction::Workspace => {
                let index = self.doc.workspaces.len();
                self.doc
                    .workspaces
                    .push(Workspace::new(uuid::Uuid::new_v4().to_string(), value));
                self.activate_workspace(index, window, cx);
            }
            NameAction::WorkspaceRename(id) => {
                if let Some(workspace) = self
                    .doc
                    .workspaces
                    .iter_mut()
                    .find(|workspace| workspace.id == id)
                {
                    workspace.name = value.to_owned();
                    self.changed(cx);
                }
            }
            NameAction::Collection => {
                let id = workspace_edit::create_collection(self.workspace_mut(), value);
                self.expanded.insert(id);
                self.active_rail = Rail::Collections;
                self.rail_visible = true;
                self.changed(cx);
            }
            NameAction::Environment => {
                let id = workspace_edit::create_environment(self.workspace_mut(), value);
                self.open_tab(json!({"kind":"environment","envId":id}), window, cx);
            }
            NameAction::Folder(parent) => {
                if let Some(id) =
                    workspace_edit::create_folder(self.workspace_mut(), &parent, value)
                {
                    self.expanded.extend([parent, id]);
                    self.changed(cx);
                }
            }
            NameAction::Rename(id) => {
                if workspace_edit::rename_node(self.workspace_mut(), &id, value) {
                    self.changed(cx);
                }
            }
            NameAction::Variable {
                environment,
                index,
                field,
            } => {
                if let Some(row) = self.environment_row(&environment, index) {
                    row[field] = json!(value);
                    self.changed(cx);
                }
            }
        }
    }

    pub(super) fn remove_resource(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.doc.settings["general"]["confirmBeforeDelete"] == false {
            self.delete_resource(&id, window, cx);
            return;
        }
        let view = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            let id = id.clone();
            dialog
                .title("Delete item?")
                .confirm()
                .child("This removes the item from the workspace.")
                .on_ok(move |_, window, cx| {
                    let _ = view.update(cx, |this, cx| this.delete_resource(&id, window, cx));
                    true
                })
        });
    }

    fn delete_resource(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_url(cx);
        let workspace = self.workspace();
        let owners =
            super::oauth_ui::oauth_owners(&workspace.id, find_node(&workspace.collections, id));
        if workspace_edit::delete_node(self.workspace_mut(), id) {
            self.forget_oauth(owners, cx);
            self.expanded.remove(id);
            self.present_active(window, cx);
            self.changed(cx);
        }
    }

    fn variable_resource(&self, id: &str) -> Option<&Value> {
        let workspace = self.workspace();
        workspace
            .environments
            .iter()
            .find(|env| env["id"] == id)
            .or_else(|| find_node(&workspace.collections, id))
    }

    fn variable_resource_mut(&mut self, id: &str) -> Option<&mut Value> {
        let workspace = self.workspace_mut();
        workspace
            .environments
            .iter_mut()
            .find(|env| env["id"] == id)
            .or_else(|| workspace_edit::find_node_mut(&mut workspace.collections, id))
    }

    pub(super) fn environment_row(&mut self, id: &str, index: usize) -> Option<&mut Value> {
        self.variable_resource_mut(id)?["variables"]
            .as_array_mut()?
            .get_mut(index)
    }

    pub(super) fn add_variable(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(resource) = self.variable_resource_mut(&id) else {
            return;
        };
        if !resource["variables"].is_array() {
            resource["variables"] = json!([]);
        }
        if let Some(rows) = resource["variables"].as_array_mut() {
            let index = rows.len();
            rows.push(json!({"key":"","value":"","enabled":true,"secret":false}));
            self.changed(cx);
            self.ask_name(
                "Variable key",
                NameAction::Variable {
                    environment: id,
                    index,
                    field: "key",
                },
                "",
                window,
                cx,
            );
        }
    }

    pub(super) fn remove_variable(&mut self, id: &str, index: usize, cx: &mut Context<Self>) {
        if let Some(rows) = self
            .variable_resource_mut(id)
            .and_then(|node| node["variables"].as_array_mut())
            && index < rows.len()
        {
            rows.remove(index);
            self.changed(cx);
        }
    }

    pub(super) fn variable_dialog(&self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, window, cx| {
            let Some(view) = weak.upgrade() else {
                return dialog;
            };
            let state = view.read(cx);
            let Some(resource) = state.variable_resource(&id) else {
                return dialog;
            };
            let p = &state.palette;
            let (scope, glyph) = if resource["kind"] == "folder" {
                ("Folder", "folder")
            } else {
                ("Collection", "stack")
            };
            let rows = resource["variables"]
                .as_array()
                .filter(|rows| !rows.is_empty());
            let option_width = px(60.);
            let delete_width = px(28.);
            let mut table = div()
                .border_1()
                .border_color(p.line)
                .rounded(px(8.))
                .overflow_hidden()
                .bg(p.bg);
            if let Some(rows) = rows {
                table = table.child(
                    h_flex()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .bg(p.raised)
                        .text_size(px(12.))
                        .font_semibold()
                        .text_color(p.dim)
                        .child(div().flex_1().min_w_0().pl_2().child("Key"))
                        .child(div().flex_1().min_w_0().pl_2().child("Value"))
                        .child(div().w(option_width).text_center().child("Enabled"))
                        .child(div().w(option_width).text_center().child("Secret"))
                        .child(div().w(delete_width)),
                );
                let mut body = div()
                    .id("scope-variables")
                    .max_h((window.viewport_size().height * 0.55).min(px(380.)))
                    .overflow_y_scroll();
                for (index, row) in rows.iter().enumerate() {
                    let mut line = h_flex()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .border_t_1()
                        .border_color(p.soft_line);
                    for (field, caption) in [("key", "Variable key"), ("value", "Variable value")] {
                        let actual = val(row, field).to_owned();
                        let masked = field == "value"
                            && row["secret"] == true
                            && state.doc.settings["privacy"]["maskSecretVariables"] != false;
                        let shown = if masked {
                            "••••••••".to_owned()
                        } else if actual.is_empty() {
                            caption.to_owned()
                        } else {
                            actual.clone()
                        };
                        let identifier = id.clone();
                        let entity = weak.clone();
                        line = line.child(
                            div()
                                .id((field, index))
                                .flex_1()
                                .min_w_0()
                                .h(px(30.))
                                .px_2()
                                .line_height(px(28.))
                                .rounded(px(6.))
                                .border_1()
                                .border_color(p.line)
                                .bg(p.input)
                                .cursor_text()
                                .hover({
                                    let hover = p.hover;
                                    move |style| style.bg(hover)
                                })
                                .line_clamp(1)
                                .text_ellipsis()
                                .text_size(px(14.))
                                .font_family(mono())
                                .text_color(if masked || actual.is_empty() {
                                    p.dim
                                } else if field == "key" {
                                    p.key
                                } else {
                                    p.text
                                })
                                .child(shown)
                                .on_click(move |_, window, cx| {
                                    let _ = entity.update(cx, |this, cx| {
                                        this.ask_name(
                                            caption,
                                            NameAction::Variable {
                                                environment: identifier.clone(),
                                                index,
                                                field,
                                            },
                                            &actual,
                                            window,
                                            cx,
                                        )
                                    });
                                }),
                        );
                    }
                    for (field, default, caption) in [
                        ("enabled", true, "Enabled for requests"),
                        ("secret", false, "Mark as secret"),
                    ] {
                        let checked = row[field].as_bool().unwrap_or(default);
                        let identifier = id.clone();
                        let entity = weak.clone();
                        line = line.child(
                            div().w(option_width).flex().justify_center().child(
                                Checkbox::new((field, index))
                                    .small()
                                    .checked(checked)
                                    .tooltip(move |window, cx| {
                                        gpui_component::tooltip::Tooltip::new(caption)
                                            .build(window, cx)
                                    })
                                    .on_click(move |checked, _, cx| {
                                        let _ = entity.update(cx, |this, cx| {
                                            if let Some(row) =
                                                this.environment_row(&identifier, index)
                                            {
                                                row[field] = json!(*checked);
                                                this.changed(cx);
                                            }
                                        });
                                    }),
                            ),
                        );
                    }
                    let identifier = id.clone();
                    let entity = weak.clone();
                    body = body.child(
                        line.child(
                            Button::new(("delete-var", index))
                                .ghost()
                                .small()
                                .w(delete_width)
                                .px_0()
                                .tooltip("Delete variable")
                                .child(icon("trash", p.dim, 14.))
                                .on_click(move |_, _, cx| {
                                    let _ = entity.update(cx, |this, cx| {
                                        this.remove_variable(&identifier, index, cx)
                                    });
                                }),
                        ),
                    );
                }
                table = table.child(body);
            } else {
                table = table.child(
                    v_flex()
                        .items_center()
                        .gap_2()
                        .p_6()
                        .child(icon("braces", p.dim, 22.))
                        .child(
                            div()
                                .text_color(p.text)
                                .font_semibold()
                                .child("No variables yet"),
                        )
                        .child(
                            div()
                                .text_color(p.dim)
                                .text_size(px(12.))
                                .text_center()
                                .child("Add a variable to reuse it as {{key}} in requests."),
                        ),
                );
            }
            let entity = weak.clone();
            let resource_id = id.clone();
            let accent = p.accent;
            dialog
                .width((window.viewport_size().width - px(32.)).min(px(720.)))
                .title(
                    h_flex()
                        .gap_3()
                        .child(
                            h_flex()
                                .size(px(38.))
                                .flex_none()
                                .justify_center()
                                .rounded(px(8.))
                                .bg(p.selected)
                                .child(icon(glyph, p.accent, 19.)),
                        )
                        .child(
                            v_flex()
                                .min_w_0()
                                .gap_1()
                                .child(
                                    div()
                                        .text_size(px(19.))
                                        .text_color(p.text)
                                        .child("Variables"),
                                )
                                .child(
                                    div()
                                        .line_clamp(1)
                                        .text_ellipsis()
                                        .text_size(px(12.))
                                        .text_color(p.dim)
                                        .child(format!("{scope} · {}", name(resource, scope))),
                                ),
                        ),
                )
                .alert()
                .button_props(DialogButtonProps::default().ok_text("Done"))
                .child(table)
                .footer(move |ok, _, window, cx| {
                    let entity = entity.clone();
                    let resource_id = resource_id.clone();
                    vec![
                        h_flex()
                            .w_full()
                            .justify_between()
                            .child(
                                Button::new("scope-add")
                                    .outline()
                                    .child(icon("plus", accent, 15.))
                                    .child("Add variable")
                                    .on_click(move |_, window, cx| {
                                        let _ = entity.update(cx, |this, cx| {
                                            this.add_variable(resource_id.clone(), window, cx)
                                        });
                                    }),
                            )
                            .child(ok(window, cx))
                            .into_any_element(),
                    ]
                })
        });
    }

    pub(super) fn confirm_workspace_delete(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let weak = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, _| {
            let entity = weak.clone();
            let id = id.clone();
            dialog
                .title("Delete workspace?")
                .confirm()
                .child("This removes its collections, environments, tabs, and history.")
                .on_ok(move |_, window, cx| {
                    let _ = entity.update(cx, |this, cx| this.delete_workspace(&id, window, cx));
                    true
                })
        });
    }

    fn delete_workspace(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self
            .doc
            .workspaces
            .iter()
            .position(|workspace| workspace.id == id)
        else {
            return;
        };
        self.sync_url(cx);
        let old_active = self.doc.active_workspace;
        if index == old_active {
            self.dismiss_cookies(window, cx);
        }
        let removed = self.doc.workspaces.remove(index);
        self.forget_oauth(
            super::oauth_ui::oauth_owners(
                &removed.id,
                removed.collections.iter().chain(&removed.tabs),
            ),
            cx,
        );
        self.purge_cookies(removed.id, cx);
        self.results.retain(|(workspace, _), _| workspace != id);
        self.pending.retain(|(workspace, _), _| workspace != id);
        if self.doc.workspaces.is_empty() {
            self.doc.workspaces.push(Workspace::new(
                uuid::Uuid::new_v4().to_string(),
                "My Workspace",
            ));
        }
        self.doc.active_workspace = if index < old_active {
            old_active - 1
        } else {
            old_active.min(self.doc.workspaces.len() - 1)
        };
        self.expanded.clear();
        self.present_active(window, cx);
        self.changed(cx);
    }

    pub(super) fn clear_history(&self, window: &mut Window, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, _| {
            let entity = weak.clone();
            dialog
                .title("Clear history?")
                .confirm()
                .child("This removes all request history for this workspace.")
                .on_ok(move |_, _, cx| {
                    let _ = entity.update(cx, |this, cx| {
                        this.workspace_mut().history.clear();
                        this.changed(cx);
                    });
                    true
                })
        });
    }

    pub(super) fn save_request_to(&mut self, id: &str, cx: &mut Context<Self>) {
        self.sync_url(cx);
        let Some(request) = self.active_request().cloned() else {
            return;
        };
        match workspace_edit::update_request(self.workspace_mut(), id, &request) {
            Ok(()) => {
                self.expanded.insert(id.to_owned());
                self.changed(cx);
                self.save_profile(cx);
            }
            Err(error) => {
                self.error = Some(error);
                cx.notify();
            }
        }
    }

    pub(super) fn import_postman(&mut self, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Import Postman JSON".into()),
        });
        cx.spawn(async move |view, cx| {
            let result = match prompt.await {
                Ok(Ok(Some(paths))) => {
                    let task = cx.background_executor().spawn(async move {
                        paths
                            .iter()
                            .map(|path| import_path(path))
                            .collect::<Vec<_>>()
                    });
                    task.await
                }
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(error)) => vec![Err(format!("Could not open import dialog: {error}"))],
            };
            let _ = view.update(cx, |this, cx| {
                let mut changed = false;
                let mut reports = Vec::new();
                for outcome in result {
                    match outcome {
                        Ok(Import::Collection(import)) => {
                            if import.skipped_auth > 0 {
                                reports.push(format!(
                                    "Skipped {} requests with unsupported authentication",
                                    import.skipped_auth
                                ));
                            }
                            this.expanded
                                .insert(val(&import.collection, "id").to_owned());
                            this.workspace_mut().collections.push(import.collection);
                            changed = true;
                        }
                        Ok(Import::Environment(environment)) => {
                            this.workspace_mut().environments.push(environment);
                            changed = true;
                        }
                        Err(error) => reports.push(error),
                    }
                }
                this.error = (!reports.is_empty()).then(|| reports.join(" · "));
                if changed {
                    this.changed(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn export_resource(&mut self, id: &str, cx: &mut Context<Self>) {
        let workspace = self.workspace();
        let (label, document) = if let Some(environment) =
            workspace.environments.iter().find(|item| item["id"] == id)
        {
            (
                name(environment, "environment").to_owned(),
                postman::export_environment(environment),
            )
        } else if let Some(collection) = workspace.collections.iter().find(|item| item["id"] == id)
        {
            (
                name(collection, "collection").to_owned(),
                postman::export_collection(collection, self.bound_environment(collection)),
            )
        } else {
            return;
        };
        let mut file_name = label.replace(
            |character: char| character.is_control() || "/\\:*?\"<>|".contains(character),
            "_",
        );
        file_name.push_str(".json");
        self.save_document(document, &file_name, cx);
    }
}

enum Import {
    Collection(postman::CollectionImport),
    Environment(Value),
}

fn import_path(path: &Path) -> Result<Import, String> {
    let result = std::fs::read(path)
        .map_err(|error| error.to_string())
        .and_then(|data| serde_json::from_slice(&data).map_err(|error| error.to_string()))
        .and_then(|document| {
            if postman::is_collection(&document) {
                postman::import_collection(&document).map(Import::Collection)
            } else if postman::is_environment(&document) {
                postman::import_environment(&document).map(Import::Environment)
            } else {
                Err("Unsupported Postman JSON".into())
            }
        });
    result.map_err(|error| format!("{}: {error}", path.display()))
}

pub(super) fn find_node<'a>(nodes: &'a [Value], id: &str) -> Option<&'a Value> {
    nodes.iter().find_map(|node| {
        if node["id"] == id {
            Some(node)
        } else {
            node["items"]
                .as_array()
                .and_then(|children| find_node(children, id))
        }
    })
}
