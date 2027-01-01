use crate::hactech::{build_single_ics, ScheduleEvent};
use quick_xml::events::Event as XmlEvent;
use quick_xml::Reader;
use reqwest::blocking::Client;
use reqwest::Method;
use std::collections::HashMap;

const ICLOUD_CALDAV_BASE: &str = "https://caldav.icloud.com";

#[derive(Debug, Clone)]
struct DavCalendar {
    href: String,
    display_name: String,
    is_calendar: bool,
}

fn origin_from_url(url: &str) -> String {
    if let Some(scheme_end) = url.find("://") {
        let rest = &url[scheme_end + 3..];
        let host_end = rest.find('/').unwrap_or(rest.len());
        return format!("{}{}", &url[..scheme_end + 3], &rest[..host_end]);
    }
    ICLOUD_CALDAV_BASE.to_string()
}

fn join_url(base_url: &str, href: &str) -> String {
    if href.starts_with("http://") || href.starts_with("https://") {
        href.to_string()
    } else if href.starts_with('/') {
        format!("{}{}", origin_from_url(base_url), href)
    } else {
        let b = base_url.trim_end_matches('/');
        format!("{b}/{href}")
    }
}

fn xml_local_name(raw: &[u8]) -> String {
    let s = String::from_utf8_lossy(raw);
    match s.rsplit_once(':') {
        Some((_, local)) => local.to_string(),
        None => s.to_string(),
    }
}

fn parse_single_href(xml: &str, target_tag: &str) -> Option<String> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut in_target = false;
    let mut in_href = false;

    loop {
        match reader.read_event() {
            Ok(XmlEvent::Start(e)) => {
                let name = xml_local_name(e.name().as_ref());
                if name == target_tag {
                    in_target = true;
                } else if in_target && name == "href" {
                    in_href = true;
                }
            }
            Ok(XmlEvent::Text(e)) if in_target && in_href => {
                let text = e.unescape().ok()?.trim().to_string();
                if !text.is_empty() {
                    return Some(text);
                }
            }
            Ok(XmlEvent::End(e)) => {
                let name = xml_local_name(e.name().as_ref());
                if name == "href" {
                    in_href = false;
                } else if name == target_tag {
                    in_target = false;
                }
            }
            Ok(XmlEvent::Eof) | Err(_) => break,
            _ => {}
        }
    }
    None
}

fn parse_calendars(xml: &str) -> Vec<DavCalendar> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut result = Vec::new();
    let mut in_response = false;
    let mut in_resourcetype = false;
    let mut current_tag = String::new();
    let mut href = String::new();
    let mut display_name = String::new();
    let mut is_calendar = false;
    let mut depth_in_prop = false;

    loop {
        match reader.read_event() {
            Ok(XmlEvent::Start(e)) => {
                let name = xml_local_name(e.name().as_ref());
                if name == "response" {
                    in_response = true;
                    href.clear();
                    display_name.clear();
                    is_calendar = false;
                    depth_in_prop = false;
                } else if in_response {
                    if name == "prop" {
                        depth_in_prop = true;
                    } else if name == "resourcetype" {
                        in_resourcetype = true;
                    } else if in_resourcetype && name == "calendar" {
                        is_calendar = true;
                    }
                    current_tag = name;
                }
            }
            Ok(XmlEvent::Empty(e)) => {
                let name = xml_local_name(e.name().as_ref());
                if in_response && in_resourcetype && name == "calendar" {
                    is_calendar = true;
                }
            }
            Ok(XmlEvent::Text(e)) if in_response => {
                let text = e.unescape().unwrap_or_default().trim().to_string();
                if !depth_in_prop && current_tag == "href" && href.is_empty() {
                    href = text;
                } else if depth_in_prop && current_tag == "displayname" {
                    display_name = text;
                }
            }
            Ok(XmlEvent::End(e)) => {
                let name = xml_local_name(e.name().as_ref());
                if name == "resourcetype" {
                    in_resourcetype = false;
                } else if name == "prop" {
                    depth_in_prop = false;
                } else if name == "response" && in_response {
                    in_response = false;
                    if !href.is_empty() {
                        result.push(DavCalendar {
                            href: href.clone(),
                            display_name: display_name.clone(),
                            is_calendar,
                        });
                    }
                }
                current_tag.clear();
            }
            Ok(XmlEvent::Eof) | Err(_) => break,
            _ => {}
        }
    }

    result
}

fn propfind(
    client: &Client,
    url: &str,
    username: &str,
    password: &str,
    depth: &str,
    body: &str,
) -> Result<(String, String), String> {
    let method = Method::from_bytes(b"PROPFIND").unwrap();
    let resp = client
        .request(method, url)
        .basic_auth(username, Some(password))
        .header("Depth", depth)
        .header("Content-Type", "application/xml; charset=utf-8")
        .body(body.to_string())
        .send()
        .map_err(|e| format!("Lỗi kết nối iCloud CalDAV: {e}"))?;

    let final_url = resp.url().to_string();
    let status = resp.status();
    if status.as_u16() == 401 || status.as_u16() == 403 {
        return Err(
            "Đăng nhập iCloud thất bại. Hãy kiểm tra email Apple ID và đảm bảo dùng App-Specific Password (không phải mật khẩu Apple ID chính)."
                .to_string(),
        );
    }
    if !status.is_success() && status.as_u16() != 207 {
        return Err(format!("iCloud CalDAV trả về lỗi HTTP {status}."));
    }

    let text = resp
        .text()
        .map_err(|e| format!("Không đọc được phản hồi từ iCloud: {e}"))?;
    Ok((final_url, text))
}

fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn discover_or_create_calendar(
    client: &Client,
    username: &str,
    app_password: &str,
    calendar_name: &str,
) -> Result<String, String> {
    let principal_xml = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:">
  <d:prop>
    <d:current-user-principal/>
  </d:prop>
</d:propfind>"#;

    let (root_url, root_body) = propfind(
        client,
        ICLOUD_CALDAV_BASE,
        username,
        app_password,
        "0",
        principal_xml,
    )?;

    let principal_href = parse_single_href(&root_body, "current-user-principal")
        .ok_or_else(|| "Không tìm thấy current-user-principal trên iCloud.".to_string())?;
    let principal_url = join_url(&root_url, &principal_href);

    let home_xml = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:prop>
    <c:calendar-home-set/>
  </d:prop>
</d:propfind>"#;

    let (p_url, p_body) = propfind(
        client,
        &principal_url,
        username,
        app_password,
        "0",
        home_xml,
    )?;

    let home_href = parse_single_href(&p_body, "calendar-home-set")
        .ok_or_else(|| "Không tìm thấy calendar-home-set trên iCloud.".to_string())?;
    let home_url = join_url(&p_url, &home_href);

    let list_xml = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:prop>
    <d:displayname/>
    <d:resourcetype/>
  </d:prop>
</d:propfind>"#;

    let (h_url, h_body) = propfind(client, &home_url, username, app_password, "1", list_xml)?;
    let calendars = parse_calendars(&h_body);

    for cal in calendars {
        if cal.is_calendar && cal.display_name.trim() == calendar_name.trim() {
            let mut url = join_url(&h_url, &cal.href);
            if !url.ends_with('/') {
                url.push('/');
            }
            return Ok(url);
        }
    }

    // Chưa có lịch -> tạo mới bằng MKCOL
    let new_cal_url = format!("{}/hactech-calendar/", h_url.trim_end_matches('/'));
    let mkcol_body = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<d:mkcol xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:set>
    <d:prop>
      <d:resourcetype>
        <d:collection/>
        <c:calendar/>
      </d:resourcetype>
      <d:displayname>{}</d:displayname>
      <c:supported-calendar-component-set>
        <c:comp name="VEVENT"/>
      </c:supported-calendar-component-set>
    </d:prop>
  </d:set>
</d:mkcol>"#,
        escape_xml(calendar_name)
    );

    let mkcol_method = Method::from_bytes(b"MKCOL").unwrap();
    let resp = client
        .request(mkcol_method, &new_cal_url)
        .basic_auth(username, Some(app_password))
        .header("Content-Type", "application/xml; charset=utf-8")
        .body(mkcol_body)
        .send()
        .map_err(|e| format!("Không tạo được lịch mới trên iCloud: {e}"))?;

    if !resp.status().is_success() && resp.status().as_u16() != 405 {
        return Err(format!(
            "iCloud từ chối tạo lịch '{calendar_name}' (HTTP {}). Bạn có thể tạo lịch tên đó trực tiếp trên iPhone rồi bấm Đồng bộ lại.",
            resp.status()
        ));
    }

    Ok(new_cal_url)
}

fn extract_uid_from_ics(ics: &str) -> Option<String> {
    for line in ics.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("UID:") {
            let uid = rest.trim();
            if !uid.is_empty() {
                return Some(uid.to_string());
            }
        }
    }
    None
}

fn fetch_existing_uid_urls(
    client: &Client,
    username: &str,
    app_password: &str,
    calendar_url: &str,
) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let report_body = r#"<?xml version="1.0" encoding="utf-8"?>
<c:calendar-query xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:prop>
    <d:getetag/>
    <c:calendar-data/>
  </d:prop>
  <c:filter>
    <c:comp-filter name="VCALENDAR">
      <c:comp-filter name="VEVENT"/>
    </c:comp-filter>
  </c:filter>
</c:calendar-query>"#;

    let report_method = Method::from_bytes(b"REPORT").unwrap();
    let resp = match client
        .request(report_method, calendar_url)
        .basic_auth(username, Some(app_password))
        .header("Depth", "1")
        .header("Content-Type", "application/xml; charset=utf-8")
        .body(report_body)
        .send()
    {
        Ok(r) if r.status().is_success() || r.status().as_u16() == 207 => r,
        _ => return map,
    };

    let final_url = resp.url().to_string();
    let body = match resp.text() {
        Ok(t) => t,
        Err(_) => return map,
    };

    let mut reader = Reader::from_str(&body);
    reader.config_mut().trim_text(false);

    let mut in_response = false;
    let mut in_href = false;
    let mut in_caldata = false;
    let mut current_href = String::new();
    let mut current_ics = String::new();

    loop {
        match reader.read_event() {
            Ok(XmlEvent::Start(e)) => {
                let name = xml_local_name(e.name().as_ref());
                if name == "response" {
                    in_response = true;
                    current_href.clear();
                    current_ics.clear();
                } else if in_response && name == "href" && current_href.is_empty() {
                    in_href = true;
                } else if in_response && name == "calendar-data" {
                    in_caldata = true;
                }
            }
            Ok(XmlEvent::Text(e)) if in_response => {
                if let Ok(text) = e.unescape() {
                    if in_href {
                        current_href.push_str(text.trim());
                    } else if in_caldata {
                        current_ics.push_str(&text);
                    }
                }
            }
            Ok(XmlEvent::CData(e)) if in_response && in_caldata => {
                current_ics.push_str(&String::from_utf8_lossy(e.as_ref()));
            }
            Ok(XmlEvent::End(e)) => {
                let name = xml_local_name(e.name().as_ref());
                if name == "href" {
                    in_href = false;
                } else if name == "calendar-data" {
                    in_caldata = false;
                } else if name == "response" && in_response {
                    in_response = false;
                    if !current_href.is_empty() {
                        if let Some(uid) = extract_uid_from_ics(&current_ics) {
                            map.insert(uid, join_url(&final_url, &current_href));
                        }
                    }
                }
            }
            Ok(XmlEvent::Eof) | Err(_) => break,
            _ => {}
        }
    }

    map
}

pub fn sync_events_to_icloud<F>(
    client: &Client,
    username: &str,
    app_password: &str,
    calendar_url: &str,
    events: &[ScheduleEvent],
    reminder_minutes: i64,
    mut on_progress: F,
) -> (usize, usize)
where
    F: FnMut(usize, usize, String),
{
    let existing_by_uid = fetch_existing_uid_urls(client, username, app_password, calendar_url);
    let total = events.len();
    let mut ok = 0usize;
    let mut fail = 0usize;

    for (i, ev) in events.iter().enumerate() {
        let idx = i + 1;
        let (event_url, is_update) = match existing_by_uid.get(&ev.uid) {
            Some(url) => (url.clone(), true),
            None => (
                format!("{}/hactech-{}.ics", calendar_url.trim_end_matches('/'), ev.id),
                false,
            ),
        };
        let ics = build_single_ics(ev, reminder_minutes);

        match client
            .put(&event_url)
            .basic_auth(username, Some(app_password))
            .header("Content-Type", "text/calendar; charset=utf-8")
            .body(ics)
            .send()
        {
            Ok(resp) if resp.status().is_success() || resp.status().as_u16() == 201 || resp.status().as_u16() == 204 => {
                ok += 1;
                let action = if is_update { "Cập nhật" } else { "Thêm mới" };
                on_progress(
                    idx,
                    total,
                    format!(
                        "[{idx}/{total}] {action}: {} - {}",
                        ev.start.format("%d/%m %H:%M"),
                        ev.summary
                    ),
                );
            }
            Ok(resp) => {
                fail += 1;
                on_progress(
                    idx,
                    total,
                    format!(
                        "[{idx}/{total}] LỖI (HTTP {}): {}",
                        resp.status(),
                        ev.summary
                    ),
                );
            }
            Err(e) => {
                fail += 1;
                on_progress(idx, total, format!("[{idx}/{total}] LỖI: {e}"));
            }
        }
    }

    (ok, fail)
}
