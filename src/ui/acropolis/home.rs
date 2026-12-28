use super::{layout::*, *};
use ratatui::style::Style;

fn meter(f: &mut Frame, r: Rect, y: u16, l: Look, name: &str, v: f64, color: Style) {
    let value = v.clamp(0., 100.);
    let n = usize::from(r.width.saturating_sub(12));
    let used = (n as f64 * value / 100.).round() as usize;
    cell(f, r, 0, y, 6, name, l.soft());
    if n > 0 {
        cell(f, r, 6, y, n as u16, &"▮".repeat(used), color);
        cell(
            f,
            r,
            6 + used as u16,
            y,
            n as u16,
            &if l.color { "▮" } else { " " }.repeat(n - used),
            l.rule(),
        );
    }
    cell(
        f,
        r,
        r.width.saturating_sub(5),
        y,
        5,
        &format!("{value:3.0}%"),
        color,
    );
}

fn plot(f: &mut Frame, r: Rect, samples: &[Option<f64>], top: f64, style: Style) {
    if r.is_empty() || top <= 0. {
        return;
    }
    let width = usize::from(r.width) * 2;
    let height = usize::from(r.height) * 4;
    let mut map = vec![0u32; usize::from(r.width) * usize::from(r.height)];
    for x in 0..width {
        let slot = x * 30 / width;
        let Some(i) = slot.checked_sub(30usize.saturating_sub(samples.len())) else {
            continue;
        };
        let Some(Some(value)) = samples.get(i) else {
            continue;
        };
        let bars = ((value / top).clamp(0., 1.) * height as f64).round() as usize;
        for dy in 0..bars {
            let y = height - 1 - dy;
            let bit = [[0, 1, 2, 6], [3, 4, 5, 7]][x % 2][y % 4];
            map[(y / 4) * usize::from(r.width) + x / 2] |= 1 << bit;
        }
    }
    for (i, row) in map.chunks(usize::from(r.width)).enumerate() {
        let text = row
            .iter()
            .map(|n| {
                if *n == 0 {
                    ' '
                } else {
                    char::from_u32(0x2800 + n).unwrap()
                }
            })
            .collect::<String>();
        cell(f, r, 0, i as u16, r.width, &text, style);
    }
}

fn rate(n: f64) -> String {
    if n >= 1048576. {
        format!("{:.2} MiB/s", n / 1048576.)
    } else if n >= 1024. {
        format!("{:.1} KiB/s", n / 1024.)
    } else {
        format!("{n:.0} B/s")
    }
}
fn pct(n: Option<f64>) -> String {
    n.map_or_else(|| "—".into(), |v| format!("{v:.0}%"))
}

impl Deck<'_> {
    pub(super) fn resources(&mut self, f: &mut Frame, g: Grid) {
        let l = self.old.look;
        let top = &self.pulse.latest;
        let s = &top.sample;
        let d = &top.devices;
        let metrics = &top.metrics;
        let cpu = pct(s["cpu_percent"].as_f64());
        let mem = s["memory_percent"].as_f64();
        if !g.summary.is_empty() {
            fill(f, g.summary, l.panel());
            cell(
                f,
                g.summary,
                1,
                0,
                g.summary.width,
                &format!(
                    "CPU  {cpu}     RAM  {}     SWAP  {}",
                    pct(mem),
                    pct(metrics.swap)
                ),
                l.ice(),
            );
            let items = metrics
                .rates
                .iter()
                .zip(["RX", "TX", "RD", "WR"])
                .filter_map(|(v, k)| v.map(|v| format!("{k}  {}", rate(v))))
                .collect::<Vec<_>>();
            cell(
                f,
                g.summary,
                1,
                1,
                g.summary.width,
                &items.join("    "),
                l.soft(),
            );
            if self.view.page == Page::Home {
                self.hit(g.summary, Hit::Navigate(Page::Monitor));
            }
            return;
        }
        if g.cpu.is_empty() {
            return;
        }
        let cpus = metrics.cores.len();
        let threads = if cpus > 0 {
            cpus as u64
        } else {
            d["logical_cpus"].as_u64().unwrap_or_default()
        };
        let title = if threads > 0 {
            format!("CPU / {threads}T   {cpu}")
        } else {
            format!("CPU   {cpu}")
        };
        let first = l.box_in(f, g.cpu, &title, false);
        let width = first.width / 2;
        let graph = |idx: usize| self.pulse.graph.iter().map(|v| v[idx]).collect::<Vec<_>>();
        plot(
            f,
            part(first, 0, 0, width, first.height.saturating_sub(1)),
            &graph(0),
            100.,
            l.good(),
        );
        let mut line = vec![];
        if let Some(freq) = metrics.mhz {
            line.push(format!("{:.2} GHz", freq / 1000.));
        }
        if let Some(deg) = metrics.degrees {
            line.push(format!("{deg:.0}°C"));
        }
        if !self.old.demo() {
            line.push("60s".to_owned());
        }
        cell(
            f,
            first,
            0,
            first.height.saturating_sub(1),
            width,
            &line.join("  "),
            l.soft(),
        );
        let grid = part(first, width + 1, 0, first.width, first.height);
        if cpus > 0 {
            let groups = usize::from(grid.height.max(1)).min(cpus);
            for i in 0..groups {
                let a = i * cpus / groups;
                let b = (i + 1) * cpus / groups;
                let label = if b == a + 1 {
                    format!("C{a}")
                } else {
                    format!("{a}-{}", b - 1)
                };
                let mut values = metrics.cores[a..b].iter().flatten().peekable();
                let n = values.clone().count();
                if values.peek().is_some() {
                    meter(
                        f,
                        grid,
                        i as u16,
                        l,
                        &label,
                        values.sum::<f64>() / n as f64,
                        if i % 2 == 0 { l.good() } else { l.ice() },
                    );
                }
            }
        }
        let middle = l.box_in(f, g.memory, "MEM / DISK", false);
        let mut y = 0;
        for (k, val, color) in [("RAM", mem, l.ice()), ("SWAP", metrics.swap, l.good())] {
            if let Some(v) = val {
                meter(f, middle, y, l, k, v, color);
                y += 1
            }
        }
        let mut disks = array(d, "disks").iter().collect::<Vec<_>>();
        let data = self.old.db.path().unwrap_or("");
        let system = disks.first().map(|d| field(d, "mount")).unwrap_or("");
        disks.sort_by_key(|d| {
            let mount = field(d, "mount");
            if mount == system {
                0
            } else if std::path::Path::new(data).starts_with(mount) {
                1
            } else {
                2
            }
        });
        for disk in disks.into_iter().take(2) {
            if let (Some(all), Some(free)) = (
                disk["total_bytes"].as_u64(),
                disk["available_bytes"].as_u64(),
            ) {
                if all > 0 {
                    meter(
                        f,
                        middle,
                        y,
                        l,
                        field(disk, "mount"),
                        100. * (1. - free as f64 / all as f64),
                        if y % 2 == 0 { l.gold() } else { l.good() },
                    );
                    y += 1
                }
            }
        }
        if let Some(v) = metrics.vram {
            meter(f, middle, y, l, "VRAM", v, l.ice())
        }
        let io = l.box_in(f, g.io, "I/O  NETWORK", false);
        let w = io.width.saturating_sub(19).min(io.width / 2);
        let h = io.height / 2;
        let rx = graph(1);
        let tx = graph(2);
        let scale = rx
            .iter()
            .chain(tx.iter())
            .flatten()
            .copied()
            .fold(1.0, f64::max);
        plot(f, part(io, 0, 0, w, h), &rx, scale, l.ice());
        plot(f, part(io, 0, h, w, h), &tx, scale, l.gold());
        for (j, (k, n)) in ["RX", "TX", "RD", "WR"]
            .iter()
            .zip(metrics.rates)
            .enumerate()
        {
            let v = n.map_or_else(|| "—".into(), rate);
            cell(
                f,
                io,
                w + 1,
                j as u16,
                io.width,
                &format!("{k}  {v}"),
                [l.ice(), l.gold(), l.panel(), l.panel()][j],
            );
        }
        if let Some(job) = self.old.job.as_ref() {
            cell(
                f,
                io,
                w + 1,
                4,
                20,
                &format!("IDX  {}", job.count.load(Ordering::Relaxed)),
                l.good(),
            )
        } else if let Some(worker) = self
            .observer
            .as_ref()
            .filter(|w| w.scanning.load(Ordering::Acquire))
        {
            cell(
                f,
                io,
                w + 1,
                4,
                20,
                &format!("IDX  {}", worker.processed.load(Ordering::Relaxed)),
                l.good(),
            )
        } else if self
            .old
            .watch
            .as_ref()
            .is_some_and(|w| w.scanning.load(Ordering::Relaxed))
        {
            cell(f, io, w + 1, 4, 20, "IDX  …", l.good())
        }
        if self.view.page == Page::Home {
            for r in [g.cpu, g.memory, g.io] {
                self.hit(r, Hit::Navigate(Page::Monitor))
            }
        }
    }

    pub(super) fn home(&mut self, f: &mut Frame, g: Grid) {
        let l = self.old.look;
        self.resources(f, g);
        self.navigation(f, g.nav);
        if !g.main.is_empty() {
            let total = self.view.rows.len();
            let label = if total == 0 {
                format!("2 {}", l.t("项目", "Projects"))
            } else {
                format!(
                    "2 {} / {}/{}",
                    l.t("活跃项目", "Projects"),
                    (self.view.pos + 1).min(total),
                    total
                )
            };
            let area = l.box_in(f, g.main, &label, self.view.zone == Zone::Main);
            let width = area.width;
            let full = width >= 57;
            let mut cols = vec![(0, 4, "ID"), (4, 19, "PROJECT")];
            if full {
                cols.extend([
                    (23, 9, "BRANCH"),
                    (32, 8, "DIFF"),
                    (40, 12, "STATE"),
                    (52, 7, "AGE"),
                ]);
            } else if width >= 47 {
                cols.extend([(23, 10, "BRANCH"), (33, 9, "STATE"), (42, 5, "AGE")]);
            } else if width >= 37 {
                cols.extend([(23, 9, "STATE"), (32, 5, "AGE")]);
            } else if width >= 30 {
                cols.push((23, 9, "STATE"));
            }
            if total > 0 {
                line(f, area, 0, l.strip());
                for &(x, w, title) in &cols {
                    cell(
                        f,
                        area,
                        x,
                        0,
                        w,
                        title,
                        l.strip().fg(l.ice().fg.unwrap_or_default()),
                    )
                }
            }
            let n = usize::from(area.height.saturating_sub(1));
            let first = offset(self.view.pos, total, n);
            for (y, i) in (first..total).take(n).enumerate() {
                let row = &self.view.rows[i];
                let y = y as u16 + 1;
                let on = i == self.view.pos;
                let repo = self.repository(field(row, "id"));
                let id = row["number"]
                    .as_u64()
                    .map_or_else(|| "—".into(), |v| format!("{v:02}"));
                let branch = repo["branch"].as_str().unwrap_or("—");
                let count = repo["modified"]
                    .as_u64()
                    .map(|m| m + repo["untracked"].as_u64().unwrap_or(0));
                let diff = count.map_or_else(|| "—".into(), |v| format!("+{v}"));
                let age = elapsed(
                    if row["touched"].is_number() {
                        &row["touched"]
                    } else {
                        &row["updated"]
                    },
                    l,
                );
                if on {
                    line(f, area, y, l.selected());
                }
                for &(x, w, name) in &cols {
                    let (value, style) = match name {
                        "ID" => (id.as_str(), l.soft()),
                        "PROJECT" => (field(row, "title"), l.panel()),
                        "BRANCH" => (branch, l.ice()),
                        "DIFF" => (
                            diff.as_str(),
                            if count.is_some() { l.good() } else { l.soft() },
                        ),
                        "STATE" => (
                            status(l, field(row, "status")),
                            if row["status"] == "active" {
                                l.good()
                            } else {
                                l.soft()
                            },
                        ),
                        _ => (age.as_str(), l.soft()),
                    };
                    let style = if on {
                        l.selected()
                            .fg(if x < 23 { l.gold() } else { style }.fg.unwrap_or_default())
                    } else {
                        style
                    };
                    cell(f, area, x, y, w - 1, value, style);
                }
                self.hit(part(area, 0, y, width, 1), Hit::Select(Zone::Main, i));
            }
            if total == 0 {
                for (i, (label, act)) in [
                    (
                        l.t("登记第一个项目", "Register a project"),
                        Action::Register,
                    ),
                    (l.t("写一句想法", "Capture an idea"), Action::Note),
                    (l.t("打开演示", "Try demo"), Action::Demo),
                ]
                .into_iter()
                .enumerate()
                {
                    let r = part(area, 0, i as u16, width, 1);
                    cell(
                        f,
                        r,
                        0,
                        0,
                        width,
                        label,
                        if self.view.pos == i {
                            l.selected()
                        } else {
                            l.panel()
                        },
                    );
                    self.hit(r, Hit::Act(act));
                }
            }
        }
        if !g.detail.is_empty() {
            let r = l.box_in(
                f,
                g.detail,
                l.t("3 工作现场", "3 Workspace"),
                self.view.zone == Zone::Side,
            );
            let row = self.current();
            let title = field(row, "title");
            if !title.is_empty() {
                let n = row["number"]
                    .as_u64()
                    .map_or_else(String::new, |v| format!("{v:02} / "));
                let goal = if field(row, "goal").is_empty() {
                    field(row, "summary")
                } else {
                    field(row, "goal")
                };
                cell(f, r, 0, 0, r.width, &format!("{n}{title}"), l.gold());
                cell(f, r, 0, 1, r.width, goal, l.panel());
                let file = if field(row, "anchor").is_empty() {
                    field(row, "path")
                } else {
                    field(row, "anchor")
                };
                let file = std::path::Path::new(file)
                    .strip_prefix(field(row, "path"))
                    .ok()
                    .and_then(|v| v.to_str())
                    .filter(|v| !v.is_empty())
                    .unwrap_or(file);
                cell(f, r, 0, 2, r.width, &path(file, r.width), l.soft());
                let step = field(row, "next_step");
                if !step.is_empty() {
                    cell(f, r, 0, 4, r.width, l.t("NEXT  下一步", "NEXT"), l.ice());
                    for (i, text) in wrap(step, r.width).iter().take(3).enumerate() {
                        cell(f, r, 0, 5 + i as u16, r.width, text, l.panel());
                    }
                }
                let repo = self.repository(field(row, "id"));
                if let Some(branch) = repo["branch"].as_str() {
                    let info = if repo["cached"] == true {
                        format!("Git  {branch}  {}", field(repo, "sampled"))
                    } else {
                        format!("Git  {branch}")
                    };
                    cell(f, r, 0, 8, r.width, &info, l.soft());
                }
                if row["touched"].is_number() {
                    cell(
                        f,
                        r,
                        0,
                        9,
                        r.width,
                        &format!(
                            "{}  {}",
                            l.t("最近活动", "Last activity"),
                            elapsed(&row["touched"], l)
                        ),
                        l.soft(),
                    );
                }
                let run = self.control.state(field(row, "id"), l);
                if !run.is_empty() {
                    let y = if r.height > 10 { 10 } else { 3 };
                    cell(f, r, 0, y, r.width, &run, l.good());
                }
                self.hit(r, Hit::Select(Zone::Side, 0));
            }
        }
        if !g.events.is_empty() {
            let a = l.box_in(
                f,
                g.events,
                l.t("活动流 / EVENTS", "Events"),
                self.view.zone == Zone::Feed,
            );
            let cap = a.height as usize;
            let start = offset(self.view.feed, self.events.len(), cap);
            for (y, i) in (start..self.events.len()).take(cap).enumerate() {
                let y = y as u16;
                let e = &self.events[i];
                let age = if e["touched"].is_number() {
                    elapsed(&e["touched"], l)
                } else {
                    field(e, "date").into()
                };
                let selected = self.view.zone == Zone::Feed && self.view.feed == i;
                let style = if selected {
                    l.selected()
                } else if y == 0 {
                    l.good()
                } else {
                    l.panel()
                };
                if selected {
                    line(f, a, y, style);
                }
                cell(
                    f,
                    a,
                    0,
                    y,
                    11,
                    &age,
                    if selected { style } else { l.soft() },
                );
                cell(f, a, 12, y, 11, field(e, "source"), style);
                let anchor = field(e, "anchor");
                let target = std::path::Path::new(anchor);
                let file = target.is_absolute()
                    && matches!(
                        field(e, "source"),
                        "OPEN" | "EDIT" | "LINK" | "NOTE" | "FOLDER"
                    );
                let result = if file {
                    e["short_path"]
                        .as_str()
                        .or_else(|| target.file_name().and_then(|s| s.to_str()))
                        .unwrap_or(anchor)
                } else {
                    anchor
                };
                let split = if result.is_empty() {
                    a.width
                } else {
                    (a.width / 2).clamp(37, 54)
                };
                cell(
                    f,
                    a,
                    24,
                    y,
                    split.saturating_sub(25),
                    field(e, "title"),
                    style,
                );
                if split < a.width {
                    let mut result = result.split_whitespace().collect::<Vec<_>>().join(" ");
                    if file {
                        result = path(&result, a.width - split);
                    }
                    cell(
                        f,
                        a,
                        split,
                        y,
                        a.width - split,
                        &result,
                        if selected { style } else { l.soft() },
                    );
                }
                self.hit(part(a, 0, y, a.width, 1), Hit::Select(Zone::Feed, i));
            }
        }
    }
}
