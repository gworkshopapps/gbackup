//! The three things a person wants to know about a backup before anything else:
//! did the last one work, when was it, and when is the next one.

use crate::*;
use gbackup_core::config::PlanState;
use gbackup_core::schedule::Hold;

/// One of the three: the answer, a few words more, and its colour. In English; translated where shown.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Fact {
    pub(crate) big: String,
    pub(crate) small: String,
    pub(crate) color: Color32,
}

fn fact(big: impl Into<String>, small: impl Into<String>, color: Color32) -> Fact {
    Fact { big: big.into(), small: small.into(), color }
}

/// [status, when, next]. `auto` is what the scheduler last found, `None` before its first look.
pub(crate) fn glance(state: &PlanState, schedule: Schedule, auto: Option<&Auto>, running: bool, now: i64) -> [Fact; 3] {
    let good = state.last_success_unix;
    // The last try did not end well: then its time is told, and that of the last good one beside it.
    // (A good backup clears all three marks, so no times are compared: two can fall into one second.)
    let newest_failed = state.last_error.is_some() || state.stopped_by_person || state.in_progress;
    let status = if running {
        fact("Running now", "", ACCENT)
    } else if state.check_problem.is_some() {
        fact("Has a problem", "see below", BAD)
    } else if state.last_error.is_some() && state.waiting_for_destination {
        fact("Not finished", "the drive or connection went away", WARN)
    } else if state.last_error.is_some() {
        fact("Failed", "see below", BAD)
    } else if newest_failed && state.stopped_by_person {
        fact("Stopped", "by you", WARN)
    } else if newest_failed {
        fact("Not finished", "it carries on with the next one", WARN)
    } else if good.is_none() {
        fact("None yet", "press Back Up Now", WARN)
    } else if state.files_before.is_some() || state.last_files == Some(0) {
        fact("Far fewer files", "see below", WARN)
    } else if state.own_files_skipped() {
        fact("Worked", "some items skipped", WARN)
    } else {
        // What was skipped then belongs to the system: "everything" would argue with the card below.
        fact("Worked", if state.last_unreadable > 0 { "all your own files are backed up" } else { "everything is backed up" }, GOOD)
    };
    let late = good.is_none_or(|t| now - t > 3 * 86_400);
    let color = if late { WARN } else { TEXT };
    let when = match (good, state.last_attempt_unix) {
        (_, Some(_)) if running => fact("just now", good.map_or("no good one yet".into(), |g| format!("the last good one: {}", human::ago_at(g, now))), color),
        (g, Some(tried)) if newest_failed => fact(human::ago_at(tried, now), g.map_or("no good one yet".into(), |g| format!("the last good one: {}", human::ago_at(g, now))), color),
        (Some(g), _) => fact(human::ago_at(g, now), day_text(g), color),
        (None, _) => fact("–", "", color),
    };
    let next = match (schedule, auto) {
        (Schedule::Off, _) => fact("Not planned", "only when you press the button", WARN),
        _ if running => fact("After this one", "", TEXT),
        (_, Some(Auto::Held { hold: Hold::DestinationUnavailable, .. })) => fact("Waiting", "for the backup's drive or network", WARN),
        (_, Some(Auto::Held { hold: Hold::LowBattery { .. }, .. })) => fact("Waiting", "for power", WARN),
        (_, Some(Auto::Held { hold: Hold::StoppedByPerson, .. })) => fact("On hold", "until you press Back Up Now", WARN),
        (_, Some(Auto::Due)) => fact("Now", "it starts by itself", TEXT),
        _ => match gbackup_core::schedule::next_run(schedule, state, now) {
            Some(t) if t > now => fact(human::until(t, now), day_text(t), TEXT),
            _ => fact("Now", "it starts by itself", TEXT),
        },
    };
    [status, when, next]
}

/// The three side by side, over everything else on the page.
pub(crate) fn glance_ui(ui: &mut egui::Ui, facts: &[Fact; 3]) {
    card(ui, |ui| {
        ui.columns(3, |cols| {
            for ((col, fact), title) in cols.iter_mut().zip(facts).zip(["Last backup", "When it was", "Next backup"]) {
                col.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.label(RichText::new(tr(title)).size(13.0).color(DIM));
                    let sign = match (title, fact.color) {
                        ("Last backup", c) if c == GOOD => Some(icon::CHECK_CIRCLE),
                        ("Last backup", c) if c == BAD || c == WARN => Some(icon::WARNING),
                        _ => None,
                    };
                    let big = tr(&fact.big);
                    fitted(ui, &sign.map_or(big.clone(), |s| ic_raw(s, &big)), 23.0, fact.color);
                    if !fact.small.is_empty() {
                        ui.label(RichText::new(tr(&fact.small)).size(14.0));
                    }
                });
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn told(state: PlanState, schedule: Schedule, auto: Option<Auto>, running: bool) -> [String; 3] {
        glance(&state, schedule, auto.as_ref(), running, NOW).map(|f| f.big)
    }

    #[test]
    fn status_when_and_next_are_told_in_every_case() {
        let hourly = Schedule::Every { hours: 1 };
        let ok = PlanState { last_success_unix: Some(NOW - 1800), last_attempt_unix: Some(NOW - 1900), last_files: Some(9), last_unreadable_own: Some(0), ..Default::default() };
        assert_eq!(glance(&ok, hourly, None, false, NOW)[0], fact("Worked", "everything is backed up", GOOD));
        assert_eq!(glance(&ok, hourly, None, false, NOW)[2].big, "in 30 min");
        assert_eq!(glance(&PlanState { last_unreadable: 3, ..ok.clone() }, hourly, None, false, NOW)[0], fact("Worked", "all your own files are backed up", GOOD));
        // Nothing yet, nothing planned.
        assert_eq!(told(PlanState::default(), Schedule::Off, None, false), ["None yet", "–", "Not planned"]);
        // The newest one failed: its time, never the green of the one before.
        let failed = PlanState { last_error: Some("x".into()), last_success_unix: Some(NOW - 2 * 86_400), last_attempt_unix: Some(NOW - 600), ..ok.clone() };
        let facts = glance(&failed, hourly, None, false, NOW);
        assert_eq!((facts[0].big.as_str(), facts[0].color, facts[1].small.as_str()), ("Failed", BAD, "the last good one: 2 days ago"));
        assert!(facts[2].big.starts_with("in "));
        // Failed in the very second of the last good one: still told as failed.
        let quick = PlanState { last_success_unix: failed.last_attempt_unix, ..failed };
        assert_eq!(glance(&quick, hourly, None, false, NOW)[1].small, "the last good one: 10 min ago");
        // Stopped by hand, away, low battery, running, damaged, skipped, emptied.
        let stopped = PlanState { stopped_by_person: true, last_attempt_unix: Some(NOW - 60), ..ok.clone() };
        assert_eq!(told(stopped, hourly, Some(Auto::Held { hold: Hold::StoppedByPerson, since_unix: NOW }), false)[..], ["Stopped", told(ok.clone(), hourly, None, false)[1].replace("30", "1").as_str(), "On hold"]);
        assert_eq!(told(ok.clone(), hourly, Some(Auto::Held { hold: Hold::DestinationUnavailable, since_unix: NOW }), false)[2], "Waiting");
        assert_eq!(told(ok.clone(), hourly, None, true)[0], "Running now");
        assert_eq!(told(ok.clone(), hourly, None, true)[2], "After this one");
        assert_eq!(told(PlanState { check_problem: Some("x".into()), ..ok.clone() }, hourly, None, false)[0], "Has a problem");
        assert_eq!(glance(&PlanState { last_unreadable_own: Some(1), ..ok.clone() }, hourly, None, false, NOW)[0], fact("Worked", "some items skipped", WARN));
        assert_eq!(told(PlanState { files_before: Some(99), ..ok.clone() }, hourly, None, false)[0], "Far fewer files");
        // Too long ago is said in colour.
        assert_eq!(glance(&PlanState { last_success_unix: Some(NOW - 7 * 86_400), ..ok }, Schedule::Off, None, false, NOW)[1].color, WARN);
    }

    #[test]
    fn what_is_to_come_is_told_in_round_numbers() {
        for (secs, words) in [(-5, "now"), (59, "now"), (60, "in 1 min"), (3600, "in 1 h"), (86_399, "in 23 h"), (86_400, "in 1 day"), (172_800, "in 2 days")] {
            assert_eq!(human::until(NOW + secs, NOW), words);
        }
    }
}
