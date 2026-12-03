use eframe::egui::{self, *};
use easytier::proto::acl::{Acl, AclV1, Chain, GroupIdentity, GroupInfo, Rule};

use crate::{form, i18n::I18n, theme::{self, icon}};

#[derive(Default)]
pub struct AclEditor {
    tab: usize,
    editing_rule: Option<(usize, Option<usize>, Rule)>,
    remove_chain: Option<usize>,
}

impl AclEditor {
    pub fn show(&mut self, ui: &mut Ui, acl: &mut Option<Acl>, tr: &I18n) {
        let acl = acl.get_or_insert_default().acl_v1.get_or_insert_with(AclV1::default);
        ui.horizontal_wrapped(|ui| {
            if acl.chains.is_empty() { ui.selectable_label(self.tab == 0, tr.t("acl.chains")).clicked().then(|| self.tab = 0); }
            for (index, chain) in acl.chains.iter().enumerate() {
                if ui.selectable_label(self.tab == index, &chain.name).clicked() { self.tab = index; }
            }
            let group_tab = acl.chains.len().max(1);
            if ui.selectable_label(self.tab == group_tab, tr.t("acl.groups")).clicked() { self.tab = group_tab; }
            ui.menu_button("+", |ui| {
                for (kind, key, name) in [(1, "inbound", "Inbound"), (2, "outbound", "Outbound"), (3, "forward", "Forward")] {
                    if ui.button(tr.t(&format!("acl.{key}"))).clicked() {
                        self.tab = acl.chains.len();
                        acl.chains.push(Chain { name: name.into(), chain_type: kind, enabled: true, default_action: 1, ..Default::default() });
                        ui.close_menu();
                    }
                }
            });
        });
        ui.separator();
        if self.tab >= acl.chains.len().max(1) {
            let group = acl.group.get_or_insert_default();
            let old_names = group.declares.iter().map(|group| group.group_name.clone()).collect::<Vec<_>>();
            Self::groups(ui, group, tr);
            let renames = old_names.iter().zip(&group.declares)
                .filter(|(old, new)| old_names.len() == group.declares.len() && !old.is_empty() && **old != new.group_name)
                .map(|(old, new)| (old.clone(), new.group_name.clone())).collect::<Vec<_>>();
            for chain in &mut acl.chains {
                for rule in &mut chain.rules {
                    for name in rule.source_groups.iter_mut().chain(rule.destination_groups.iter_mut()) {
                        if let Some((_, new)) = renames.iter().find(|(old, _)| old == name) { *name = new.clone(); }
                    }
                }
            }
        } else if acl.chains.is_empty() {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| {
                theme::icon(ui, icon::SHIELD, 36.0, theme::GREEN);
                ui.heading(tr.t("acl.chains"));
                ui.weak(tr.t("acl.help"));
                ui.horizontal_wrapped(|ui| {
                    for (kind, key, name) in [(1, "inbound", "Inbound"), (2, "outbound", "Outbound"), (3, "forward", "Forward")] {
                        if theme::button(ui, icon::PLUS, &tr.t(&format!("acl.{key}")), theme::GREEN).clicked() {
                            self.tab = acl.chains.len();
                            acl.chains.push(Chain { name: name.into(), chain_type: kind, enabled: true, default_action: 1, ..Default::default() });
                        }
                    }
                });
            });
            ui.add_space(20.0);
        } else {
            self.tab = self.tab.min(acl.chains.len() - 1);
            let chain_index = self.tab;
            let chain = &mut acl.chains[chain_index];
            form::labeled_string(ui, tr, "acl.chain.name", &mut chain.name);
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut chain.enabled, tr.t("acl.rule.enabled"));
                enum_select(ui, "chain_type", &mut chain.chain_type, &[(1, tr.t("acl.inbound")), (2, tr.t("acl.outbound")), (3, tr.t("acl.forward"))]);
                ui.label(tr.t("acl.default_action"));
                action_select(ui, "default_action", &mut chain.default_action, tr);
                if theme::text_button(ui, icon::TRASH, "").clicked() { self.remove_chain = Some(chain_index); }
            });
            if theme::button(ui, icon::PLUS, &tr.t("acl.add_rule"), theme::GREEN).clicked() {
                self.editing_rule = Some((chain_index, None, Rule {
                    enabled: true, protocol: 5, action: 1, priority: chain.rules.len() as u32, ..Default::default()
                }));
            }
            let mut remove = None;
            Grid::new("acl_rules").striped(true).min_col_width(70.0).show(ui, |ui| {
                for key in ["acl.rule.name", "acl.rule.protocol", "acl.rule.action", "acl.rule.enabled"] { ui.strong(tr.t(key)); }
                ui.label(""); ui.end_row();
                for (index, rule) in chain.rules.iter_mut().enumerate() {
                    ui.label(&rule.name);
                    ui.label(protocol_name(rule.protocol, tr));
                    ui.label(tr.t(if rule.action == 2 { "acl.drop" } else { "acl.allow" }));
                    ui.checkbox(&mut rule.enabled, "");
                    ui.horizontal(|ui| {
                        if theme::text_button(ui, icon::PENCIL, "").clicked() { self.editing_rule = Some((chain_index, Some(index), rule.clone())); }
                        if theme::text_button(ui, icon::TRASH, "").clicked() { remove = Some(index); }
                    });
                    ui.end_row();
                }
            });
            if let Some(index) = remove { chain.rules.remove(index); }
        }
        if let Some(index) = self.remove_chain {
            let mut close = false;
            Window::new(tr.t("acl.delete_chain_confirm")).collapsible(false).resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO).show(ui.ctx(), |ui| {
                    ui.horizontal(|ui| {
                        if theme::secondary(ui, icon::CLOSE, &tr.t("web.common.cancel")).clicked() { close = true; }
                        if theme::button(ui, icon::TRASH, &tr.text("删除", "Delete"), theme::RED).clicked() {
                            acl.chains.remove(index);
                            self.tab = 0;
                            close = true;
                        }
                    });
                });
            if close { self.remove_chain = None; }
        }
        self.rule_dialog(ui.ctx(), acl, tr);
    }

    fn groups(ui: &mut Ui, group: &mut GroupInfo, tr: &I18n) {
        ui.label(tr.t("acl.group.help"));
        ui.strong(tr.t("acl.group.declares"));
        let mut remove = None;
        for (index, group) in group.declares.iter_mut().enumerate() {
            ui.push_id(index, |ui| {
                ui.horizontal(|ui| {
                    let width = ((ui.available_width() - 38.0) / 2.0).max(50.0);
                    ui.add_sized([width, 30.0], TextEdit::singleline(&mut group.group_name).hint_text(tr.t("acl.group.name")));
                    ui.add_sized([width, 30.0], TextEdit::singleline(&mut group.group_secret).hint_text(tr.t("acl.group.secret")).password(true));
                    if theme::text_button(ui, icon::TRASH, "").clicked() { remove = Some(index); }
                });
            });
        }
        if let Some(index) = remove { group.declares.remove(index); }
        if theme::secondary(ui, icon::PLUS, &tr.text("添加组", "Add group")).clicked() {
            group.declares.push(GroupIdentity::default());
        }
        ui.label(tr.t("acl.group.members"));
        form::string_list(ui, &mut group.members, &tr.text("加入组", "Join group"), "group-name");
    }

    fn rule_dialog(&mut self, ctx: &egui::Context, acl: &mut AclV1, tr: &I18n) {
        let Some((chain_index, index, rule)) = self.editing_rule.as_mut() else { return };
        let mut open = true;
        let mut save = false;
        let mut cancel = false;
        Window::new(tr.t("acl.edit_rule")).open(&mut open).collapsible(false)
            .default_width(520.0).max_height(560.0).anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ScrollArea::vertical().max_height(430.0).show(ui, |ui| {
                    form::labeled_string(ui, tr, "acl.rule.name", &mut rule.name);
                    form::labeled_string(ui, tr, "acl.rule.description", &mut rule.description);
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut rule.enabled, tr.t("acl.rule.enabled"));
                        ui.label(tr.text("优先级", "Priority"));
                        ui.add(DragValue::new(&mut rule.priority).range(0..=65535));
                    });
                    ui.horizontal(|ui| {
                        ui.label(tr.t("acl.rule.protocol"));
                        enum_select(ui, "rule_protocol", &mut rule.protocol, &[
                            (5, tr.t("acl.any")), (1, "TCP".into()), (2, "UDP".into()),
                            (3, "ICMP".into()), (4, "ICMPv6".into()),
                        ]);
                        ui.label(tr.t("acl.rule.action"));
                        action_select(ui, "rule_action", &mut rule.action, tr);
                    });
                    for (key, values, hint) in [
                        ("acl.rule.src_ips", &mut rule.source_ips, "192.168.0.0/16"),
                        ("acl.rule.dst_ips", &mut rule.destination_ips, "10.0.0.0/24"),
                        ("acl.rule.src_ports", &mut rule.source_ports, "1024-65535"),
                        ("acl.rule.dst_ports", &mut rule.ports, "80, 443"),
                        ("acl.rule.src_groups", &mut rule.source_groups, "group"),
                        ("acl.rule.dst_groups", &mut rule.destination_groups, "group"),
                    ] {
                        form::list_field(ui, tr, key, values, hint);
                    }
                    ui.horizontal(|ui| {
                        ui.label(tr.t("acl.rule.rate_limit"));
                        ui.add(DragValue::new(&mut rule.rate_limit));
                        ui.label(tr.t("acl.rule.burst_limit"));
                        ui.add(DragValue::new(&mut rule.burst_limit));
                    });
                    ui.checkbox(&mut rule.stateful, tr.t("acl.rule.stateful"));
                });
                theme::divider(ui);
                ui.horizontal(|ui| {
                    cancel = theme::secondary(ui, icon::CLOSE, &tr.t("web.common.cancel")).clicked();
                    save = theme::button(ui, icon::SAVE, &tr.t("web.common.save"), theme::GREEN).clicked();
                });
            });
        if save {
            if let Some(chain) = acl.chains.get_mut(*chain_index) {
                if let Some(index) = *index { chain.rules[index] = rule.clone(); }
                else { chain.rules.push(rule.clone()); }
                chain.rules.sort_by_key(|rule| std::cmp::Reverse(rule.priority));
            }
        }
        if save || cancel || !open { self.editing_rule = None; }
    }
}

fn enum_select(ui: &mut Ui, id: &str, value: &mut i32, options: &[(i32, String)]) {
    ComboBox::from_id_salt(id).selected_text(options.iter().find(|(n, _)| n == value).map(|(_, label)| label.as_str()).unwrap_or("?"))
        .width(80.0).show_ui(ui, |ui| {
            for (n, label) in options { ui.selectable_value(value, *n, label); }
        });
}

fn action_select(ui: &mut Ui, id: &str, value: &mut i32, tr: &I18n) {
    enum_select(ui, id, value, &[(1, tr.t("acl.allow")), (2, tr.t("acl.drop"))]);
}

fn protocol_name(value: i32, tr: &I18n) -> String {
    match value { 1 => "TCP".into(), 2 => "UDP".into(), 3 => "ICMP".into(), 4 => "ICMPv6".into(), _ => tr.t("acl.any") }
}
