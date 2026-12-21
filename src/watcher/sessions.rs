//! Why a detected session did or did not trigger rules, what Optimizer did,
//! and how much VRAM was free at each step. Data only; no process control.
use super::{detection::Detected, detection::Vip, now_ms, Event, Gpu};
use serde::Serialize;
use std::collections::HashMap;
use std::time::Duration;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Outcome {
    pub(crate) at: u64,
    pub(crate) key: String,
    pub(crate) target: String,
    pub(crate) kind: &'static str,
    pub(crate) action: &'static str,
    pub(crate) result: &'static str,
    pub(crate) reason: Option<&'static str>,
    pub(crate) mib: Option<u64>,
    pub(crate) latency_ms: Option<u64>,
}

impl Outcome {
    pub fn new(
        target: &str,
        kind: &'static str,
        action: &'static str,
        result: &'static str,
    ) -> Self {
        Self {
            at: now_ms(),
            key: if kind == "service" {
                format!("svc:{target}")
            } else {
                target.into()
            },
            target: target.into(),
            kind,
            action,
            result,
            reason: None,
            mib: None,
            latency_ms: None,
        }
    }

    pub fn app(name: &str, path: &str, action: &'static str, result: &'static str) -> Self {
        let mut outcome = Self::new(name, "app", action, result);
        outcome.key = format!("app:{path}");
        outcome
    }

    pub fn reason(mut self, reason: &'static str) -> Self {
        self.reason = Some(reason);
        self
    }

    pub fn latency(mut self, elapsed: Duration) -> Self {
        self.latency_ms = Some(elapsed.as_millis() as u64);
        self
    }
}

pub(super) fn source_label(source: &str) -> (&'static str, &'static str) {
    match source {
        "steam" => ("Steam", "Steam"),
        "lutris" => ("Lutris", "Lutris"),
        "game" => ("proces gry", "game process"),
        "productive" => ("program produkcyjny", "production app"),
        "launched" => ("uruchomiony program", "launched program"),
        _ => ("reguła VIP", "VIP rule"),
    }
}

/// Polish and English explanation of a detection decision.
pub(super) fn reason_text(vip: &Vip) -> (String, String) {
    let (source_pl, source_en) = source_label(vip.source);
    match vip.reason {
        "profile" => (
            "VIP z aktywnym presetem · własna reguła VIP".into(),
            "VIP with active preset · custom VIP rule".into(),
        ),
        "presetSource" => (
            format!("VIP z aktywnym presetem · {source_pl}"),
            format!("VIP with active preset · {source_en}"),
        ),
        "prepared" => (
            "VIP · przygotowane uruchomienie".into(),
            "VIP · prepared launch".into(),
        ),
        "manualPreset" => (
            "pominięto · preset Manual czeka na Twoje polecenie".into(),
            "skipped · the Manual preset waits for your command".into(),
        ),
        "sourceDisabled" => (
            format!("pominięto · w Regułach wyłączono traktowanie źródła „{source_pl}” jako VIP"),
            format!("skipped · treating “{source_en}” as VIP is turned off in Rules"),
        ),
        "presetClass" => (
            "pominięto · aktywny preset nie obejmuje tej klasy programów".into(),
            "skipped · the active preset does not include this class of programs".into(),
        ),
        other => (format!("pominięto · {other}"), format!("skipped · {other}")),
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SessionRecord {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) source: &'static str,
    pub(crate) triggers: bool,
    pub(crate) reason: &'static str,
    pub(crate) phase: Option<&'static str>,
    pub(crate) max_gpu_mib: Option<u64>,
    pub(crate) started: u64,
    pub(crate) ended: Option<u64>,
    pub(crate) note: Option<&'static str>,
}

#[derive(Default)]
pub(super) struct Tracker {
    live: HashMap<String, SessionRecord>,
    ended: Vec<SessionRecord>,
}

impl Tracker {
    pub fn update(&mut self, vips: &[Vip], events: &mut Vec<Event>) {
        let now = now_ms();
        for vip in vips {
            let (pl, en) = reason_text(vip);
            let (source_pl, source_en) = source_label(vip.source);
            match self.live.get_mut(&vip.id) {
                None => {
                    events.push(Event::new(
                        // A desktop notice only where the user expects a
                        // launcher or rule to act; generic classes stay quiet.
                        if vip.triggers || matches!(vip.source, "game" | "productive") {
                            "info"
                        } else {
                            "notice"
                        },
                        format!("Wykryto · {} · {source_pl} · {pl}", vip.name),
                        format!("Detected · {} · {source_en} · {en}", vip.name),
                    ));
                    self.live.insert(
                        vip.id.clone(),
                        SessionRecord {
                            id: vip.id.clone(),
                            name: vip.name.clone(),
                            source: vip.source,
                            triggers: vip.triggers,
                            reason: vip.reason,
                            phase: vip.phase,
                            max_gpu_mib: vip.gpu_mib.filter(|&m| m > 0),
                            started: now,
                            ended: None,
                            note: None,
                        },
                    );
                }
                Some(record) => {
                    if record.triggers != vip.triggers || record.reason != vip.reason {
                        events.push(Event::new(
                            "info",
                            format!("Zmiana decyzji · {} · {pl}", vip.name),
                            format!("Decision changed · {} · {en}", vip.name),
                        ));
                        record.triggers = vip.triggers;
                        record.reason = vip.reason;
                    }
                    if vip.phase != record.phase && vip.phase.is_some() {
                        if vip.phase == Some("rendering") {
                            events.push(Event::new(
                                "info",
                                format!("{} · proces gry lub klienta korzysta z GPU", vip.name),
                                format!("{} · the game or client process uses the GPU", vip.name),
                            ));
                        }
                        record.phase = vip.phase;
                    }
                    if let Some(mib) = vip.gpu_mib {
                        record.max_gpu_mib = Some(record.max_gpu_mib.unwrap_or(0).max(mib));
                    }
                }
            }
        }
        let gone: Vec<String> = self
            .live
            .keys()
            .filter(|id| !vips.iter().any(|v| &v.id == *id))
            .cloned()
            .collect();
        for id in gone {
            let mut record = self.live.remove(&id).unwrap();
            record.ended = Some(now);
            let short = now.saturating_sub(record.started) < 45_000;
            if record.source == "lutris" && record.max_gpu_mib.is_none() && short {
                record.note = Some("launcherExited");
                events.push(Event::new(
                    "warning",
                    format!(
                        "{} · Sesja Lutris zakończyła się po {} s bez procesu korzystającego z GPU. Launcher mógł wygasnąć przed startem gry lub gra działa na innym komputerze.",
                        record.name,
                        now.saturating_sub(record.started) / 1000
                    ),
                    format!(
                        "{} · The Lutris session ended after {} s without a GPU process. The launcher may have exited before the game started, or the game runs on another computer.",
                        record.name,
                        now.saturating_sub(record.started) / 1000
                    ),
                ));
            } else {
                let (source_pl, source_en) = source_label(record.source);
                events.push(Event::new(
                    "info",
                    format!("Zakończono sesję · {} · {source_pl}", record.name),
                    format!("Session ended · {} · {source_en}", record.name),
                ));
            }
            self.ended.insert(0, record);
        }
        self.ended.truncate(12);
    }

    pub fn recent(&self) -> Vec<SessionRecord> {
        let mut list: Vec<_> = self.live.values().cloned().collect();
        list.sort_by_key(|r| std::cmp::Reverse(r.started));
        list.extend(self.ended.iter().cloned());
        list
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Measurement {
    pub(crate) phase: &'static str,
    pub(crate) at: u64,
    pub(crate) elapsed_ms: u64,
    pub(crate) used_mib: Option<u64>,
    pub(crate) free_mib: Option<u64>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Episode {
    pub(crate) id: u64,
    pub(crate) trigger: String,
    pub(crate) prepared: bool,
    pub(crate) started: u64,
    pub(crate) ended: Option<u64>,
    pub(crate) cancelled: bool,
    pub(crate) measurements: Vec<Measurement>,
    pub(crate) outcomes: Vec<Outcome>,
}

impl Episode {
    fn has(&self, phase: &str) -> bool {
        self.measurements.iter().any(|m| m.phase == phase)
    }
}

#[derive(Default)]
pub(super) struct Episodes {
    list: Vec<Episode>,
    next: u64,
    vip_since: Option<u64>,
}

impl Episodes {
    pub fn active(&self) -> bool {
        self.list.first().is_some_and(|e| e.ended.is_none())
    }

    pub fn start(&mut self, trigger: String, prepared: bool, gpu: Option<&Gpu>) {
        self.next += 1;
        let started = now_ms();
        self.list.insert(
            0,
            Episode {
                id: self.next,
                trigger,
                prepared,
                started,
                ended: None,
                cancelled: false,
                measurements: Vec::new(),
                outcomes: Vec::new(),
            },
        );
        self.list.truncate(6);
        self.vip_since = (!prepared).then_some(started);
        self.record("beforeRules", gpu);
    }

    pub fn record(&mut self, phase: &'static str, gpu: Option<&Gpu>) {
        let Some(episode) = self.list.first_mut().filter(|e| e.ended.is_none()) else {
            return;
        };
        let at = now_ms();
        episode.measurements.push(Measurement {
            phase,
            at,
            elapsed_ms: at.saturating_sub(episode.started),
            used_mib: gpu.map(|g| g.used_mib),
            free_mib: gpu.map(|g| g.free_mib),
        });
    }

    pub fn recorded(&self, phase: &str) -> bool {
        self.list
            .first()
            .is_some_and(|e| e.ended.is_none() && e.has(phase))
    }

    pub fn record_outcomes(&mut self, outcomes: &[Outcome]) {
        if let Some(episode) = self.list.first_mut().filter(|e| e.ended.is_none()) {
            episode.outcomes.extend(outcomes.iter().cloned());
            if episode.outcomes.len() > 64 {
                let excess = episode.outcomes.len() - 64;
                episode.outcomes.drain(..excess);
            }
        }
    }

    /// Records when targets finished and, 15 s after a VIP started, a
    /// settled reading. A game may size its pools at start, so the later
    /// reading only shows what was free, not what the game used.
    pub fn progress(&mut self, pending: bool, gpu: Option<&Gpu>, found: &Detected) {
        if !self.active() {
            return;
        }
        if !pending && !self.recorded("targetsDone") {
            self.record("targetsDone", gpu);
        }
        let prepared = self.list[0].prepared;
        if prepared
            && self.vip_since.is_none()
            && found.vips.iter().any(|v| v.triggers)
            && self.recorded("launched")
        {
            self.vip_since = Some(now_ms());
            self.record("vipStarted", gpu);
        }
        if let Some(since) = self.vip_since {
            if now_ms().saturating_sub(since) >= 15_000 && !self.recorded("vipSettled") {
                self.record("vipSettled", gpu);
            }
        }
    }

    pub fn needs_fast_poll(&self) -> bool {
        self.active() && !self.recorded("vipSettled") && self.vip_since.is_some()
    }

    pub fn note_cancelled(&mut self) {
        if let Some(episode) = self.list.first_mut().filter(|e| e.ended.is_none()) {
            episode.cancelled = true;
        }
    }

    pub fn end(&mut self, gpu: Option<&Gpu>) {
        self.record("restored", gpu);
        if let Some(episode) = self.list.first_mut() {
            episode.ended.get_or_insert_with(now_ms);
        }
        self.vip_since = None;
    }

    pub fn list(&self) -> Vec<Episode> {
        self.list.clone()
    }
}
