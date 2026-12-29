use crate::date::Date;
use serde::{Deserialize, Serialize};
const DAY: i64 = 86400;
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum Repeat {
    #[default]
    Once,
    Daily,
    Weekdays,
    Weekends,
}
impl Repeat {
    pub const ALL: [Self; 4] = [Self::Once, Self::Daily, Self::Weekdays, Self::Weekends];
    pub fn label(self) -> &'static str {
        match self {
            Self::Once => "Once",
            Self::Daily => "Daily",
            Self::Weekdays => "Weekdays",
            Self::Weekends => "Weekends",
        }
    }
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Alarm {
    pub minute: i64,
    pub repeat: Repeat,
    pub next: Option<i64>,
}
impl Alarm {
    pub fn set(&mut self, now: i64, enabled: bool) {
        self.minute = self.minute.rem_euclid(1440);
        self.next = None;
        if !enabled {
            return;
        }
        for offset in 0..=7 {
            let at = now.div_euclid(DAY) * DAY + offset * DAY + self.minute * 60;
            let weekend = Date::of(at).weekday() >= 5;
            if at > now
                && match self.repeat {
                    Repeat::Once | Repeat::Daily => true,
                    Repeat::Weekdays => !weekend,
                    Repeat::Weekends => weekend,
                }
            {
                self.next = Some(at);
                break;
            }
        }
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Settings {
    pub alarms: Vec<Alarm>,
    pub snooze: Option<i64>,
    pub ringing: Option<i64>,
    pub browsers: bool,
    pub steam: bool,
    pub torrents: bool,
}
impl Settings {
    pub fn sources(&self) -> [bool; 3] {
        [self.browsers, self.steam, self.torrents]
    }
    pub fn upcoming(&self) -> Option<i64> {
        self.alarms.iter().filter_map(|a| a.next).chain(self.snooze).min()
    }
    pub fn check(&mut self, now: i64) -> bool {
        let mut changed = false;
        let mut due = None;
        for a in &mut self.alarms {
            if let Some(at) = a.next.filter(|v| *v <= now) {
                changed = true;
                if now.saturating_sub(at) <= 600 {
                    due = Some(at);
                }
                a.set(now, a.repeat != Repeat::Once);
            }
        }
        if let Some(at) = self.snooze.filter(|v| *v <= now) {
            changed = true;
            if now.saturating_sub(at) <= 600 {
                due = Some(at);
            }
            self.snooze = None;
        }
        if let Some(at) = due {
            self.ringing = Some(at);
        }
        changed
    }
    pub fn dismiss(&mut self, now: i64, snooze: bool) {
        if self.ringing.take().is_some() && snooze {
            self.snooze = Some((now.div_euclid(60) + 9) * 60);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crossing_midnight_and_skipping_the_weekend() {
        let friday = Date::new(2026, 1, 2).at(23 * 60 + 57);
        let mut a = Alarm { minute: 20, repeat: Repeat::Weekdays, next: None };
        a.set(friday, true);
        assert_eq!(a.next, Some(Date::new(2026, 1, 5).at(20)));
        a.repeat = Repeat::Weekends;
        a.set(friday, true);
        assert_eq!(a.next, Some(Date::new(2026, 1, 3).at(20)));
    }
    #[test]
    fn fire_once_restore_snooze_and_skip_old_alarms() {
        let mut a = Alarm { minute: 30, ..Alarm::default() };
        a.set(0, true);
        let mut s = Settings { alarms: vec![a], ..Settings::default() };
        assert!(!s.check(1799));
        assert!(s.check(1800));
        assert_eq!(s.ringing, Some(1800));
        assert!(!s.check(1801));
        assert_eq!(s.upcoming(), None);
        s.dismiss(1801, true);
        let mut s: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(s.upcoming(), Some(2340));
        assert!(s.check(2341));
        s.dismiss(2341, false);
        assert_eq!(s.ringing, None);
        s.alarms[0].repeat = Repeat::Daily;
        s.alarms[0].set(2400, true);
        assert!(s.check(2 * DAY + 4000));
        assert_eq!(s.ringing, None);
        assert_eq!(s.upcoming(), Some(3 * DAY + 1800));
    }
}
