use chrono::{DateTime, FixedOffset, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use reqwest::blocking::Client;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const LOGIN_API_URL: &str = "https://sinhvien.hactech.edu.vn/api/login";
const SCHEDULE_API_URL: &str = "https://sinhvien.hactech.edu.vn/api/schedules/getSchedule";

#[derive(Debug, Clone)]
pub struct ScheduleEvent {
    pub id: String,
    pub uid: String,
    pub summary: String,
    pub start: DateTime<FixedOffset>,
    pub end: DateTime<FixedOffset>,
    pub location: String,
    pub description: String,
}

fn vn_offset() -> FixedOffset {
    FixedOffset::east_opt(7 * 3600).expect("valid UTC+7 offset")
}

pub fn login_hactech(
    client: &Client,
    account: &str,
    password: &str,
) -> Result<(String, String), String> {
    let resp = client
        .post(LOGIN_API_URL)
        .header("Accept", "application/json, text/plain, */*")
        .header("Content-Type", "application/json;charset=utf-8")
        .header("Referer", "https://sinhvien.hactech.edu.vn/")
        .json(&json!({
            "account": account.trim(),
            "password": password,
            "totp_code": ""
        }))
        .send()
        .map_err(|e| format!("Lỗi kết nối tới cổng sinh viên: {e}"))?;

    let status = resp.status();
    let body = resp.text().unwrap_or_default();

    if !status.is_success() {
        let detail = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|v| v.get("message").and_then(|m| m.as_str()).map(|s| s.to_string()))
            .unwrap_or(body);
        return Err(format!("Đăng nhập HACTECH thất bại (HTTP {status}): {detail}"));
    }

    let data: Value =
        serde_json::from_str(&body).map_err(|e| format!("JSON đăng nhập không hợp lệ: {e}"))?;
    let token = data
        .get("token")
        .and_then(|t| t.as_str())
        .ok_or_else(|| "API đăng nhập không trả về 'token'.".to_string())?
        .to_string();
    let display_name = data
        .get("logged_in_user")
        .and_then(|n| n.as_str())
        .unwrap_or(account)
        .to_string();

    Ok((token, display_name))
}

pub fn fetch_schedules(client: &Client, token: &str) -> Result<Vec<Value>, String> {
    let mut items_by_id: BTreeMap<String, Value> = BTreeMap::new();
    let mut page: u32 = 0;

    loop {
        let url = format!("{SCHEDULE_API_URL}?pageSize=100&page={page}");
        let resp = client
            .get(&url)
            .header("Accept", "application/json, text/plain, */*")
            .header("Authorization", format!("Bearer {token}"))
            .header("Referer", "https://sinhvien.hactech.edu.vn/students/schedule")
            .send()
            .map_err(|e| format!("Lỗi tải lịch học: {e}"))?;

        let status = resp.status();
        if status.as_u16() == 401 || status.as_u16() == 403 {
            return Err(format!(
                "Phiên đăng nhập hết hạn hoặc không hợp lệ (HTTP {status})."
            ));
        }
        if !status.is_success() {
            return Err(format!("API lấy lịch trả về lỗi HTTP {status}."));
        }

        let payload: Value = resp
            .json()
            .map_err(|e| format!("Không thể đọc dữ liệu JSON lịch học: {e}"))?;

        let rows = match payload.get("data").and_then(|d| d.as_array()) {
            Some(r) if !r.is_empty() => r,
            _ => break,
        };

        let before = items_by_id.len();
        for row in rows {
            if let Some(id_val) = row.get("id") {
                let id_str = match id_val {
                    Value::Number(n) => n.to_string(),
                    Value::String(s) => s.clone(),
                    _ => continue,
                };
                items_by_id.insert(id_str, row.clone());
            }
        }

        let last_page = payload.get("lastPage").and_then(|v| v.as_u64()).unwrap_or(1);
        let current_page = payload.get("page").and_then(|v| v.as_u64()).unwrap_or(1);
        if current_page >= last_page || items_by_id.len() == before {
            break;
        }
        page += 1;
    }

    Ok(items_by_id.into_values().collect())
}

fn parse_hhmm(s: &str) -> Option<NaiveTime> {
    let mut parts = s.trim().split(':');
    let h: u32 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    NaiveTime::from_hms_opt(h, m, 0)
}

fn parse_local_date(raw_date: &str) -> Result<NaiveDate, String> {
    let dt = DateTime::parse_from_rfc3339(raw_date)
        .map_err(|e| format!("Ngày không hợp lệ '{raw_date}': {e}"))?;
    Ok(dt.with_timezone(&vn_offset()).date_naive())
}

pub fn parse_schedule_item(item: &Value) -> Result<ScheduleEvent, String> {
    let id = match item.get("id") {
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::String(s)) => s.clone(),
        _ => return Err("Thiếu trường id trong buổi học.".to_string()),
    };

    let raw_date = item
        .get("date")
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("Buổi học {id} thiếu trường date."))?;
    let local_date = parse_local_date(raw_date)?;

    let period = item.get("period");
    let list_period = item.get("listPeriod").and_then(|v| v.as_array());

    let start_str = period
        .and_then(|p| p.get("startHour"))
        .and_then(|v| v.as_str())
        .or_else(|| {
            list_period
                .and_then(|arr| arr.first())
                .and_then(|p| p.get("startHour"))
                .and_then(|v| v.as_str())
        })
        .unwrap_or("07:00");

    let end_str = period
        .and_then(|p| p.get("endHour"))
        .and_then(|v| v.as_str())
        .or_else(|| {
            list_period
                .and_then(|arr| arr.last())
                .and_then(|p| p.get("endHour"))
                .and_then(|v| v.as_str())
        })
        .unwrap_or("08:00");

    let start_time = parse_hhmm(start_str).unwrap_or_else(|| NaiveTime::from_hms_opt(7, 0, 0).unwrap());
    let end_time = parse_hhmm(end_str).unwrap_or_else(|| NaiveTime::from_hms_opt(8, 0, 0).unwrap());

    let offset = vn_offset();
    let start = offset
        .from_local_datetime(&NaiveDateTime::new(local_date, start_time))
        .single()
        .ok_or_else(|| "Không tạo được thời gian bắt đầu.".to_string())?;
    let end = offset
        .from_local_datetime(&NaiveDateTime::new(local_date, end_time))
        .single()
        .ok_or_else(|| "Không tạo được thời gian kết thúc.".to_string())?;

    let subject = item.get("subject");
    let subject_name = subject
        .and_then(|s| s.get("name"))
        .and_then(|v| v.as_str())
        .unwrap_or("Lịch học HACTECH");
    let subject_code = subject
        .and_then(|s| s.get("code"))
        .and_then(|v| v.as_str())
        .unwrap_or("");

    let mut prefixes = Vec::new();
    if item
        .get("leaveApplicationId")
        .map(|v| !v.is_null())
        .unwrap_or(false)
    {
        prefixes.push("[Nghỉ]");
    }
    if item.get("isCompensation").and_then(|v| v.as_i64()) == Some(1) {
        prefixes.push("[Học bù]");
    }
    let summary = if prefixes.is_empty() {
        subject_name.to_string()
    } else {
        format!("{} {}", prefixes.join(" "), subject_name)
    };

    let location = item
        .get("locationName")
        .and_then(|v| v.as_str())
        .or_else(|| {
            item.get("location")
                .and_then(|l| l.get("name"))
                .and_then(|v| v.as_str())
        })
        .unwrap_or("")
        .to_string();

    let mut desc_lines = Vec::new();
    if !subject_code.is_empty() {
        desc_lines.push(format!("Mã môn: {subject_code}"));
    }
    if let (Some(sp), Some(ep)) = (
        period.and_then(|p| p.get("startPeriodName")).and_then(|v| v.as_str()),
        period.and_then(|p| p.get("endPeriodName")).and_then(|v| v.as_str()),
    ) {
        desc_lines.push(format!("Tiết: {sp} - {ep} ({start_str} - {end_str})"));
    }
    if let Some(teacher) = item
        .get("user")
        .and_then(|u| u.get("name"))
        .and_then(|v| v.as_str())
    {
        desc_lines.push(format!("Giảng viên: {teacher}"));
    }
    if let Some(sub_teacher) = item
        .get("substituteUser")
        .and_then(|u| u.get("name"))
        .and_then(|v| v.as_str())
    {
        desc_lines.push(format!("Giảng viên dạy thay: {sub_teacher}"));
    }
    if let Some(ci) = item.get("classInfo") {
        let groups = ci
            .get("groupOfClassCodes")
            .and_then(|v| v.as_array())
            .filter(|a| !a.is_empty())
            .or_else(|| ci.get("classCodes").and_then(|v| v.as_array()));
        if let Some(arr) = groups {
            let names: Vec<&str> = arr.iter().filter_map(|v| v.as_str()).collect();
            if !names.is_empty() {
                desc_lines.push(format!("Lớp/Nhóm: {}", names.join(", ")));
            }
        }
    }
    if let Some(week) = item
        .get("week")
        .and_then(|w| w.get("name"))
        .and_then(|v| v.as_str())
    {
        desc_lines.push(format!("Tuần: {week}"));
    }

    Ok(ScheduleEvent {
        uid: format!("hactech-{id}@sinhvien.hactech.edu.vn"),
        id,
        summary,
        start,
        end,
        location,
        description: desc_lines.join("\n"),
    })
}

fn escape_ics(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\r', "")
        .replace(';', "\\;")
        .replace(',', "\\,")
}

fn fmt_ics_utc(dt: DateTime<Utc>) -> String {
    dt.format("%Y%m%dT%H%M%SZ").to_string()
}

pub fn build_vevent(ev: &ScheduleEvent, reminder_minutes: i64) -> String {
    let mut out = String::new();
    out.push_str("BEGIN:VEVENT\r\n");
    out.push_str(&format!("UID:{}\r\n", ev.uid));
    out.push_str(&format!("DTSTAMP:{}\r\n", fmt_ics_utc(Utc::now())));
    out.push_str(&format!("DTSTART:{}\r\n", fmt_ics_utc(ev.start.with_timezone(&Utc))));
    out.push_str(&format!("DTEND:{}\r\n", fmt_ics_utc(ev.end.with_timezone(&Utc))));
    out.push_str(&format!("SUMMARY:{}\r\n", escape_ics(&ev.summary)));
    if !ev.location.is_empty() {
        out.push_str(&format!("LOCATION:{}\r\n", escape_ics(&ev.location)));
    }
    if !ev.description.is_empty() {
        out.push_str(&format!("DESCRIPTION:{}\r\n", escape_ics(&ev.description)));
    }
    if reminder_minutes > 0 {
        out.push_str("BEGIN:VALARM\r\n");
        out.push_str("ACTION:DISPLAY\r\n");
        out.push_str(&format!(
            "DESCRIPTION:{}\r\n",
            escape_ics(&format!("Sắp đến giờ học: {}", ev.summary))
        ));
        out.push_str(&format!("TRIGGER:-PT{}M\r\n", reminder_minutes));
        out.push_str("END:VALARM\r\n");
    }
    out.push_str("END:VEVENT\r\n");
    out
}

pub fn build_single_ics(ev: &ScheduleEvent, reminder_minutes: i64) -> String {
    let mut out = String::new();
    out.push_str("BEGIN:VCALENDAR\r\n");
    out.push_str("VERSION:2.0\r\n");
    out.push_str("PRODID:-//HACTECH Calendar//VN\r\n");
    out.push_str("CALSCALE:GREGORIAN\r\n");
    out.push_str(&build_vevent(ev, reminder_minutes));
    out.push_str("END:VCALENDAR\r\n");
    out
}

pub fn build_full_ics(
    events: &[ScheduleEvent],
    calendar_name: &str,
    reminder_minutes: i64,
) -> String {
    let mut out = String::new();
    out.push_str("BEGIN:VCALENDAR\r\n");
    out.push_str("VERSION:2.0\r\n");
    out.push_str("PRODID:-//HACTECH Calendar//VN\r\n");
    out.push_str("CALSCALE:GREGORIAN\r\n");
    out.push_str(&format!("X-WR-CALNAME:{}\r\n", escape_ics(calendar_name)));
    out.push_str("X-WR-TIMEZONE:Asia/Ho_Chi_Minh\r\n");
    for ev in events {
        out.push_str(&build_vevent(ev, reminder_minutes));
    }
    out.push_str("END:VCALENDAR\r\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Datelike;

    #[test]
    fn test_parse_vietnam_timezone() {
        let item = json!({
            "id": 79756,
            "date": "2027-01-15T17:00:00.000Z",
            "period": {
                "startHour": "12:45",
                "endHour": "16:45",
                "startPeriodName": "Tiết 5",
                "endPeriodName": "Tiết 8"
            },
            "subject": { "code": "18UMH13", "name": "Thiết kế giao diện ứng dụng" },
            "user": { "name": "Lưu Tiến Lợi" },
            "classInfo": { "groupOfClassCodes": ["CNTT K18 N3"] },
            "week": { "name": "Tuần 21" },
            "locationName": "Phòng 304",
            "isCompensation": 0,
            "leaveApplicationId": null
        });

        let ev = parse_schedule_item(&item).unwrap();
        assert_eq!(ev.start.year(), 2027);
        assert_eq!(ev.start.month(), 1);
        assert_eq!(ev.start.day(), 16);
        assert_eq!(ev.start.format("%H:%M").to_string(), "12:45");
        assert_eq!(ev.end.format("%H:%M").to_string(), "16:45");
        assert_eq!(ev.summary, "Thiết kế giao diện ứng dụng");

        let ics = build_single_ics(&ev, 15);
        assert!(ics.contains("UID:hactech-79756@sinhvien.hactech.edu.vn"));
        assert!(ics.contains("TRIGGER:-PT15M"));
    }
}
