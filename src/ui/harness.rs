use super::{
    action::{Command, Confirm},
    work::{array, field, App},
};
use crate::harness;
use anyhow::Result;
use serde_json::Value;

impl App<'_> {
    pub fn handoff_menu(&mut self) -> Result<()> {
        let l = self.look;
        let mut items = vec![];
        if let Some(desk) = &self.desk {
            let files = desk.selected_files(self.db)?;
            if !files.is_empty() {
                items.push((
                    format!(
                        "{}  {}",
                        l.t("文件名与大小", "File name and size"),
                        files.len()
                    ),
                    Command::Share("file", files.join(",")),
                ));
                if files.len() == 1 {
                    let (name, size): (String, u64) = self.db.query_row(
                        "SELECT title,size FROM inventory_items WHERE id=?",
                        [&files[0]],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )?;
                    if crate::files::inventory::can_excerpt(&name, size) {
                        items.push((
                            l.t("预览文本摘录", "Preview excerpt").into(),
                            Command::Share("excerpt", files[0].clone()),
                        ));
                    }
                }
            }
        } else if !self.id().is_empty()
            && !self
                .db
                .prepare("SELECT 1 FROM highlights WHERE record_id=?")?
                .exists([self.id()])?
        {
            if self.record["privacy"] == "request" {
                items.push((
                    l.t("标题与核实字段", "Title and verified fields").into(),
                    Command::Share("record", self.id().into()),
                ));
                if !array(&self.record, "files").is_empty() {
                    items.push((
                        l.t("附正文摘录", "Include excerpt").into(),
                        Command::Share("text", self.id().into()),
                    ));
                }
            } else if crate::model::access_preview(self.db, self.id()).is_ok() {
                items.push((
                    l.t("逐次询问权限", "Access settings").into(),
                    Command::Access,
                ));
            }
        }
        for item in harness::queue(self.db)? {
            let title = field(&item, "name");
            let state = match field(&item, "state") {
                "proposed" => l.t("待审核", "Review"),
                "sent" => l.t("已领取", "Sent"),
                _ => l.t("待领取", "Ready"),
            };
            items.push((format!("{state}  {title}"), Command::Ticket(item)));
        }
        if self.desk.is_none() && self.record["privacy"] == "request" {
            items.push((l.t("撤回逐次询问", "Revoke access").into(), Command::Access));
        }
        if items.is_empty() {
            self.sheet(
                l.t("MCP 交接", "MCP handoff"),
                vec![l.t("暂无待办", "Empty queue").into()],
                None,
                None,
            );
        } else {
            self.menu(l.t("MCP 交接", "MCP handoff"), items, false, None);
        }
        Ok(())
    }

    pub fn ticket_menu(&mut self, item: Value) {
        let l = self.look;
        let token = field(&item, "token").to_owned();
        let mut items = vec![];
        let proposed = item["state"] == "proposed";
        if proposed {
            items.push((
                l.t("查看建议", "Review").into(),
                Command::Proposal(token.clone()),
            ));
        }
        items.push((
            if proposed {
                l.t("放弃建议", "Discard")
            } else {
                l.t("撤回授权", "Revoke")
            }
            .into(),
            Command::Revoke(token),
        ));
        self.menu(field(&item, "name"), items, false, Some(Command::Handoff));
    }

    pub fn share_preview(&mut self, kind: &str, id: &str) -> Result<()> {
        let plan = harness::preview(self.db, kind, id)?;
        let data = &plan["content"];
        let l = self.look;
        let mut lines = vec![
            l.t(
                "本工作区 MCP 客户端    一次    15 分钟",
                "Workspace MCP client    One use    15 minutes",
            )
            .into(),
            l.t(
                "客户端可能将材料交给远程模型。",
                "The client may send this material to a remote model.",
            )
            .into(),
            String::new(),
        ];
        if matches!(kind, "file" | "excerpt") {
            let files = data["files"]
                .as_array()
                .map_or(std::slice::from_ref(data), Vec::as_slice);
            for f in files {
                lines.push(format!("{}    {} B", field(f, "name"), f["bytes"]));
            }
        } else {
            lines.push(format!(
                "{}    {}",
                field(data, "title"),
                field(data, "kind")
            ));
            for fact in array(data, "facts") {
                lines.push(format!(
                    "{}    {}",
                    field(fact, "field"),
                    field(fact, "value")
                ));
            }
        }
        if let Some(text) = data["excerpt"].as_str() {
            lines.push(String::new());
            lines.push(text.into());
        }
        self.sheet(
            l.t("授权材料", "Approve material"),
            lines,
            Some(Confirm::Share(plan)),
            Some(Command::Handoff),
        );
        Ok(())
    }

    pub fn proposal(&mut self, token: &str) -> Result<()> {
        let plan = harness::review(self.db, token)?;
        let l = self.look;
        let action = field(&plan["suggestion"], "action");
        let label = match action {
            "tag" => l.t("添加标签", "Add tag"),
            "alias" => l.t("添加别名", "Add alias"),
            "note" => l.t("待核实笔记", "Pending note"),
            "link" => l.t("关联档案", "Link records"),
            "attach" => l.t("关联原件", "Link file"),
            "organize" => l.t("分组整理", "Organize"),
            _ => l.t("新建档案", "New record"),
        };
        let mut lines = vec![
            field(&plan["source"], "name").into(),
            String::new(),
            label.into(),
        ];
        if let Some(target) = plan["destination"]["name"].as_str() {
            lines.push(target.into());
        }
        if let Some(kind) = plan["suggestion"]["category"].as_str() {
            lines.push(super::view::label(l, kind).into());
        }
        lines.push(field(&plan["suggestion"], "value").into());
        for f in array(&plan, "files") {
            lines.push(format!("{}    {} B", field(f, "name"), f["bytes"]));
            if action == "organize" {
                if let Some(group) = f["group"].as_str() {
                    lines.push(format!(
                        "  {}    {}",
                        super::view::label(l, field(f, "category")),
                        group
                    ));
                } else {
                    lines.push(l.t("  跳过", "  Skip").into())
                }
            }
        }
        self.sheet(
            l.t("采纳建议", "Accept proposal"),
            lines,
            Some(Confirm::Proposal(plan)),
            Some(Command::Handoff),
        );
        Ok(())
    }
}
