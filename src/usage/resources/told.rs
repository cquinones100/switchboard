//! The Resources view as the core protocol tells it, from the same items and
//! head the terminal's board draws (`resources::view`): what each tab and its
//! processes use, who is at a slot of the queue for heavy work, and the whole
//! computer. A process's own two minutes, directory and start are asked for by
//! themselves (`Wanted::Process`), since every one's would make the view too
//! much to send at each reading.

use serde_json::Value;
use switchboard_protocol as wire;
use switchboard_protocol::state as is;

use super::{CPU_HEAVY, History, MEMORY_HEAVY, Proc, is_slot};
use crate::items::{Item, Target};

/// The view's line: it is read so only while it is in front.
pub const LINE: &str = "Read every 3 seconds while in front";

/// A process at one core shows a little under it, however busy it is.
const CORE_PEGGED: f64 = 95.0;

/// To a tenth, which is all that is shown.
fn tenth(cpu: f64) -> f64 {
    (cpu * 10.0).round() / 10.0
}

fn number(value: &Value) -> u32 {
    let n = value.as_u64().unwrap_or_default();
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn words(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

fn history_in(of: &Value) -> is::UsageHistory {
    let list = |key: &str| of[key].as_array().into_iter().flatten();
    is::UsageHistory {
        cpu: list("cpuHistory")
            .filter_map(Value::as_f64)
            .map(tenth)
            .collect(),
        memory: list("memoryHistory").filter_map(Value::as_u64).collect(),
    }
}

fn process(p: &Value) -> is::Process {
    let cpu = p["cpu"].as_f64().unwrap_or_default();
    let memory = p["memory"].as_u64().unwrap_or_default();
    let name = words(&p["name"]);
    let command = words(&p["command"]);
    is::Process {
        pid: number(&p["pid"]),
        command: if command.is_empty() {
            name.clone()
        } else {
            command
        },
        name,
        cpu: tenth(cpu),
        memory,
        cpu_heavy: cpu >= CORE_PEGGED,
        memory_heavy: memory >= MEMORY_HEAVY,
    }
}

/// What the tab an item of the view is uses, none for a slot's.
pub fn tab(item: &Item) -> Option<is::TabResources> {
    let Target::Tab(tab) = item.target else {
        return None;
    };
    if is_slot(item) {
        return None;
    }
    let d = &item.data;
    let cpu = d["cpu"].as_f64()?;
    let memory = d["memory"].as_u64()?;
    let tree = d["tree"].as_array().into_iter().flatten();
    let mut processes: Vec<is::Process> = tree.map(process).collect();
    let weight = |p: &is::Process| p.cpu / CPU_HEAVY + p.memory as f64 / MEMORY_HEAVY as f64;
    processes.sort_by(|a, b| weight(b).total_cmp(&weight(a)));
    Some(is::TabResources {
        tab: wire::TabId(tab.0),
        cpu: tenth(cpu),
        memory,
        cpu_heavy: cpu >= CPU_HEAVY,
        memory_heavy: memory >= MEMORY_HEAVY,
        processes,
        history: history_in(d),
    })
}

/// The command an item of the view is, at a slot or waiting for one.
pub fn slot(item: &Item) -> Option<is::SlotUse> {
    let Target::Tab(tab) = item.target else {
        return None;
    };
    let d = &item.data;
    is_slot(item).then(|| is::SlotUse {
        tab: wire::TabId(tab.0),
        command: words(&d["command"]),
        place: (d["waiting"] == true).then(|| number(&d["place"])),
        since: d["since"].as_i64().unwrap_or_default() * 1000,
    })
}

/// What the view holds beside its items, from its head.
pub fn holds(head: &Value) -> is::ViewHolds {
    let bytes = |key: &str| head[key].as_u64().unwrap_or_default();
    let slots = head["slots"].as_array().into_iter().flatten();
    is::ViewHolds::Resources {
        computer: head["cores"].is_u64().then(|| is::Computer {
            cpu: head["cpu"].as_f64().map(tenth),
            cores: number(&head["cores"]),
            memory_used: bytes("memoryUsed"),
            memory_total: bytes("memoryTotal"),
            history: history_in(head),
            own_cpu: tenth(head["ownCpu"].as_f64().unwrap_or_default()),
            own_memory: bytes("ownMemory"),
        }),
        slots: slots
            .map(|k| is::Slots {
                name: words(&k["heading"]),
                cap: number(&k["cap"]),
                held: number(&k["held"]),
            })
            .collect(),
    }
}

/// More of a process under a tab's panes, but what only the kernel says of it
/// (when it started, its directory). None for any other process.
pub fn detail(procs: &[Proc], history: &History, pid: u32) -> Option<is::ProcessDetail> {
    let (_, kept) = history.procs.get(&pid)?;
    let its = procs.iter().find(|p| p.pid == pid)?;
    let parent = procs.iter().find(|p| p.pid == its.ppid);
    Some(is::ProcessDetail {
        pid,
        started: None,
        directory: None,
        parent: parent.map(|p| is::ParentProcess {
            pid: p.pid,
            name: p.name.clone(),
        }),
        history: is::UsageHistory {
            cpu: kept.iter().map(|(cpu, _)| tenth(*cpu)).collect(),
            memory: kept.iter().map(|(_, memory)| *memory).collect(),
        },
    })
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::super::{TabPanes, Top, tab_usage, view, with_slots};
    use super::*;
    use crate::mux::{PaneId, TabId};
    use crate::slots::{Board, Hold, Kind, Use};

    fn proc(pid: u32, ppid: u32, name: &str, cpu: f64, memory: u64) -> Proc {
        Proc {
            pid,
            ppid,
            name: name.into(),
            command: format!("{name} run"),
            cpu,
            memory,
        }
    }

    #[test]
    fn a_tab_is_told_with_its_processes_heaviest_first_and_the_slots_apart() {
        let list = [
            proc(100, 1, "zsh", 0.0, 1 << 20),
            proc(101, 100, "claude", 21.04, 600 << 20),
            proc(102, 101, "node", 96.0, 1800 << 20),
        ];
        let tabs = [TabPanes {
            tab: TabId(3),
            index: 3,
            name: "build".into(),
            pids: vec![100],
        }];
        let mut history = History::default();
        let usage = tab_usage(&tabs, &list);
        history.add(Instant::now(), &usage, Some((38.0, 21 << 30)));
        let top = Top {
            cpu: Some(38.0),
            cores: 10,
            memory_used: 21 << 30,
            memory_total: 32 << 30,
            own_cpu: 2.0,
            own_memory: 84 << 20,
        };
        let mut data = view(&tabs, Some(&list), Some(1), &history, Some(&top));
        let mut board = Board::default();
        board.report(Use {
            pid: 9,
            child: None,
            pane: PaneId(1),
            kind: Kind::Build,
            hold: Hold::Waiting,
            since: 100,
            came: 1,
            command: "cargo build".into(),
        });
        let tab_of = |_| Some((TabId(3), 3, "build".into()));
        with_slots(&mut data, &board.kinds(|_| 2), tab_of, 160);

        let waits = slot(&data.items[0]).unwrap();
        assert_eq!((waits.place, waits.since), (Some(1), 100_000));
        assert_eq!(tab(&data.items[0]), None);

        let told = tab(&data.items[1]).unwrap();
        assert_eq!(
            (told.cpu, told.cpu_heavy, told.memory_heavy),
            (117.0, true, false)
        );
        let pids: Vec<u32> = told.processes.iter().map(|p| p.pid).collect();
        assert_eq!(pids, [102, 101, 100]);
        assert_eq!(told.processes[0].command, "node run");
        assert!(told.processes[0].cpu_heavy, "a core pegged reads under it");
        assert_eq!(told.history.cpu, [117.0]);
        assert_eq!(slot(&data.items[1]), None);

        let is::ViewHolds::Resources { computer, slots } = holds(&data.head) else {
            panic!("what the view holds");
        };
        let computer = computer.unwrap();
        assert_eq!((computer.cpu, computer.cores), (Some(38.0), 10));
        assert_eq!(computer.history.memory, [21 << 30]);
        assert_eq!((slots[0].name.as_str(), slots[0].cap), ("Builds", 2));

        let more = detail(&list, &history, 102).unwrap();
        assert_eq!(more.parent.unwrap().name, "claude");
        assert_eq!(more.history.cpu, [96.0]);
        assert_eq!(detail(&list, &history, 1), None, "under no pane");
    }
}
