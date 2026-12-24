//! The dates recorders write, read and shown the way Python's datetime does.

use chrono::{DateTime, Days, FixedOffset, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Weekday};

/// Python's datetime: local clock time from a name, or an instant from a tag.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Moment {
    Local(NaiveDateTime),
    Zoned(DateTime<FixedOffset>),
}

impl Moment {
    /// `datetime.fromisoformat`
    pub fn parse(text: &str) -> Option<Self> {
        let text: Vec<char> = text.chars().collect();
        let split = separator(&text)?;
        let mut date = day(&text[..split.min(text.len())])?;
        let Some(time) = text.get(split + 1..) else { return Some(Self::Local(date.into())) };
        let zone = ['-', '+', 'Z'].iter().find_map(|sign| time.iter().position(|c| c == sign));
        let mut clock = clock(&time[..zone.unwrap_or(time.len())], zone.is_some())?;
        if clock == [24, 0, 0, 0] {
            clock[0] = 0;
            date = date.checked_add_days(Days::new(1))?;
        }
        let [hour, minute, second, micro] = clock;
        let at = date.and_time(NaiveTime::from_hms_micro_opt(hour, minute, second, micro)?);
        let Some(zone) = zone else { return Some(Self::Local(at)) };
        let offset = if time[zone] == 'Z' {
            if zone + 1 < time.len() {
                return None;
            }
            0
        } else {
            let [hours, minutes, seconds, _] = self::clock(&time[zone + 1..], false)?;
            let total = (hours * 3600 + minutes * 60 + seconds) as i32;
            if time[zone] == '-' { -total } else { total }
        };
        FixedOffset::east_opt(offset)?.from_local_datetime(&at).single().map(Self::Zoned)
    }

    /// `isoformat(timespec="seconds")`
    pub fn iso(&self) -> String {
        let (at, zone) = match self {
            Self::Local(at) => (*at, String::new()),
            Self::Zoned(at) => {
                let offset = at.offset().local_minus_utc();
                let (sign, size) = (if offset < 0 { '-' } else { '+' }, offset.abs());
                let mut zone = format!("{sign}{:02}:{:02}", size / 3600, size / 60 % 60);
                if size % 60 > 0 {
                    zone += &format!(":{:02}", size % 60);
                }
                (at.naive_local(), zone)
            }
        };
        format!("{}{zone}", at.format("%Y-%m-%dT%H:%M:%S"))
    }

    /// `astimezone()`: a time without a zone is taken as this computer's own.
    pub fn local(&self) -> DateTime<Local> {
        match self {
            Self::Zoned(at) => at.with_timezone(&Local),
            Self::Local(at) => Local.from_local_datetime(at).earliest().unwrap_or_else(|| {
                // The hour that is skipped when summer time starts. Python uses the offset from before it.
                let before = Local.from_utc_datetime(&(*at - chrono::Duration::days(1)));
                (*at - *before.offset()).and_utc().with_timezone(&Local)
            }),
        }
    }
}

/// Where the date ends. Any one character may stand between it and the time.
fn separator(text: &[char]) -> Option<usize> {
    let digit = |index: usize| text.get(index).is_some_and(char::is_ascii_digit);
    Some(match text.len() {
        0..7 => return None,
        7 => 7,
        length if text[4] == '-' => match (text[5], text.get(8)) {
            ('W', Some('-')) if length == 9 => return None,
            ('W', Some('-')) if digit(10) => 8,
            ('W', Some('-')) => 10,
            ('W', _) => 8,
            _ => 10,
        },
        length if text[4] == 'W' => match (7..length).find(|index| !digit(*index)).unwrap_or(length) {
            end if end < 9 => end,
            end if end % 2 == 0 => 7,
            _ => 8,
        },
        _ => 8,
    })
}

fn number(text: &[char]) -> Option<u32> {
    let digits = !text.is_empty() && text.iter().all(char::is_ascii_digit);
    digits.then(|| text.iter().fold(0, |total, c| total * 10 + u32::from(*c) - 48))
}

fn day(text: &[char]) -> Option<NaiveDate> {
    let year = number(text.get(..4)?)? as i32;
    let dashed = usize::from(text.get(4) == Some(&'-'));
    let rest = &text[4 + dashed..];
    let date = if rest.first() == Some(&'W') {
        let week = number(rest.get(1..3)?)?;
        let day = match &rest[3..] {
            [] => 1,
            [day] if dashed == 0 => number(&[*day])?,
            ['-', day] if dashed == 1 => number(&[*day])?,
            _ => return None,
        };
        let day = Weekday::try_from(day.checked_sub(1)? as u8).ok()?;
        NaiveDate::from_isoywd_opt(year, week, day)?
    } else {
        let day = match rest.get(2..)? {
            [a, b] if dashed == 0 => [*a, *b],
            ['-', a, b] if dashed == 1 => [*a, *b],
            _ => return None,
        };
        NaiveDate::from_ymd_opt(year, number(&rest[..2])?, number(&day)?)?
    };
    (year > 0).then_some(date)
}

/// `HH[:MM[:SS[.ffffff]]]` with or without the colons. Python lets stray characters
/// stand between a time and its zone, so `zoned` lets them through here too.
fn clock(text: &[char], zoned: bool) -> Option<[u32; 4]> {
    let mut parts = [0; 4];
    let mut at = 0;
    let colon = text.get(2) == Some(&':');
    for index in 0..3 {
        parts[index] = number(text.get(at..at + 2)?)?;
        at += 2;
        match text.get(at) {
            None => return Some(parts),
            Some(_) if at + 1 == text.len() => return zoned.then_some(parts),
            Some(':') if colon && index < 2 => at += 1,
            Some('.' | ',') => {
                at += 1;
                break;
            }
            _ if colon => return None,
            _ => {}
        }
    }
    let fraction = &text[at..];
    number(&fraction[..fraction.len().min(6)])?;
    if !zoned && !fraction.iter().all(char::is_ascii_digit) {
        return None;
    }
    parts[3] = (0..6).fold(0, |total, index| total * 10 + fraction.get(index).map_or(0, |c| u32::from(*c) - 48));
    Some(parts)
}
