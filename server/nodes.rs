use serde_json::{Map, Value, json};
use serde_yaml::Value as YamlValue;
use url::Url;
use percent_encoding::percent_decode_str;

use crate::parser::{decode_base64_loose, is_subscription_link_line};

#[derive(Debug, Clone)]
pub struct ParsedNode {
    pub name: String,
    pub protocol: String,
    pub server: String,
    pub port: Option<u16>,
    pub detail_json: String,
}

#[derive(Debug, Clone)]
pub struct NodeParseOutcome {
    pub format: String,
    pub status: String,
    pub error: Option<String>,
    pub nodes: Vec<ParsedNode>,
}

fn starts_with_ignore_ascii_case(haystack: &str, prefix: &str) -> bool {
    haystack
        .as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

fn contains_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    let hay = haystack.as_bytes();
    let needle = needle.as_bytes();
    if needle.is_empty() {
        return true;
    }
    hay.windows(needle.len())
        .any(|window| window.eq_ignore_ascii_case(needle))
}

fn truncate_error(raw: &str) -> String {
    let mut out: String = raw.chars().take(200).collect();
    if raw.chars().count() > 200 {
        out.push('…');
    }
    out
}

fn unsupported(format: &str, message: &str) -> NodeParseOutcome {
    NodeParseOutcome {
        format: format.into(),
        status: "unsupported".into(),
        error: Some(message.into()),
        nodes: Vec::new(),
    }
}

fn finish(
    format: &str,
    nodes: Vec<ParsedNode>,
    failed: usize,
    extra_error: Option<String>,
) -> NodeParseOutcome {
    let error = if failed > 0 {
        Some(match extra_error {
            Some(existing) => format!("{existing}；{failed} 个节点未能完整解析"),
            None => format!("{failed} 个节点未能完整解析"),
        })
    } else {
        extra_error
    };
    NodeParseOutcome {
        format: format.into(),
        status: if failed > 0 { "partial".into() } else { "ok".into() },
        error,
        nodes,
    }
}

fn parse_port_str(raw: &str) -> Option<u16> {
    let raw = raw.trim().trim_matches(['"', '\'']);
    raw.parse::<u16>().ok().filter(|port| *port > 0)
}

fn parse_port_value(value: Option<&Value>) -> Option<u16> {
    match value? {
        Value::Number(number) => number
            .as_u64()
            .and_then(|n| u16::try_from(n).ok())
            .filter(|port| *port > 0),
        Value::String(text) => parse_port_str(text),
        _ => None,
    }
}

fn json_str(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => {
            let trimmed = text.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        }
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn first_json_str(obj: &Map<String, Value>, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| obj.get(*key).and_then(json_str))
}

fn json_path<'a>(mut value: &'a Value, path: &[&str]) -> Option<&'a Value> {
    for segment in path {
        value = if let Ok(index) = segment.parse::<usize>() {
            value.get(index)?
        } else {
            value.get(*segment)?
        };
    }
    Some(value)
}

fn is_builtin_outbound(obj: &Map<String, Value>) -> bool {
    let kind = obj.get("type").and_then(Value::as_str).unwrap_or("");
    let tag = obj.get("tag").and_then(Value::as_str).unwrap_or("");
    const BUILTIN_KINDS: &[&str] = &[
        "direct",
        "block",
        "dns",
        "selector",
        "urltest",
        "freedom",
        "blackhole",
        "loopback",
    ];
    const BUILTIN_TAGS: &[&str] = &["direct", "block", "dns-out", "dns"];
    BUILTIN_KINDS
        .iter()
        .any(|candidate| kind.eq_ignore_ascii_case(candidate))
        || BUILTIN_TAGS
            .iter()
            .any(|candidate| tag.eq_ignore_ascii_case(candidate))
}

fn json_object_node(value: &Value, index: usize) -> Option<ParsedNode> {
    let obj = value.as_object()?;
    let name = first_json_str(obj, &["name", "ps", "tag", "remarks", "remark", "title"]);
    let protocol = first_json_str(obj, &["type", "protocol"])
        .unwrap_or_default()
        .to_ascii_lowercase();
    let server = first_json_str(obj, &["server", "address", "add", "host"])
        .or_else(|| {
            json_path(value, &["settings", "vnext", "0", "address"]).and_then(json_str)
        })
        .or_else(|| {
            json_path(value, &["settings", "servers", "0", "address"]).and_then(json_str)
        })
        .or_else(|| json_path(value, &["settings", "address"]).and_then(json_str))
        .or_else(|| first_json_str(obj, &["server_name"]));
    let port = parse_port_value(obj.get("port"))
        .or_else(|| parse_port_value(obj.get("server_port")))
        .or_else(|| parse_port_value(obj.get("serverPort")))
        .or_else(|| parse_port_value(json_path(value, &["settings", "vnext", "0", "port"])))
        .or_else(|| parse_port_value(json_path(value, &["settings", "servers", "0", "port"])))
        .or_else(|| parse_port_value(json_path(value, &["settings", "port"])));

    if server.is_none() && protocol.is_empty() {
        return None;
    }
    let server = server.unwrap_or_default();
    let name = name.unwrap_or_else(|| {
        if server.is_empty() {
            format!("节点 {}", index + 1)
        } else {
            server.clone()
        }
    });
    let protocol = if protocol.is_empty() {
        "unknown".to_string()
    } else {
        protocol
    };
    let detail_json = serde_json::to_string(value).unwrap_or_else(|_| "{}".into());
    Some(ParsedNode {
        name,
        protocol,
        server,
        port,
        detail_json,
    })
}

fn parse_json_array_nodes(arr: &[Value], format: &str, filter_builtin: bool) -> NodeParseOutcome {
    let mut nodes = Vec::new();
    let mut failed = 0usize;
    for (index, item) in arr.iter().enumerate() {
        if filter_builtin
            && item
                .as_object()
                .is_some_and(is_builtin_outbound)
        {
            continue;
        }
        match json_object_node(item, index) {
            Some(node) => nodes.push(node),
            None => failed += 1,
        }
    }
    finish(format, nodes, failed, None)
}

fn parse_json_document(value: &Value) -> Option<NodeParseOutcome> {
    if let Some(obj) = value.as_object() {
        if let Some(proxies) = obj.get("proxies").and_then(Value::as_array) {
            return Some(parse_json_array_nodes(proxies, "json", false));
        }
        if let Some(outbounds) = obj.get("outbounds").and_then(Value::as_array) {
            return Some(parse_json_array_nodes(outbounds, "sing-box", true));
        }
        if let Some(servers) = obj.get("servers").and_then(Value::as_array) {
            return Some(parse_json_array_nodes(servers, "v2ray-json", false));
        }
        if obj.contains_key("server")
            && (obj.contains_key("server_port") || obj.contains_key("port"))
        {
            return json_object_node(value, 0).map(|node| {
                finish("v2ray-json", vec![node], 0, None)
            });
        }
        return None;
    }
    if let Some(arr) = value.as_array() {
        if arr.is_empty() {
            return Some(finish("json", Vec::new(), 0, None));
        }
        if !arr.iter().all(Value::is_object) {
            return None;
        }
        let outcome = parse_json_array_nodes(arr, "json", false);
        if outcome.nodes.is_empty() && outcome.status == "ok" {
            return None;
        }
        return Some(outcome);
    }
    None
}

fn yaml_get<'a>(map: &'a serde_yaml::Mapping, key: &str) -> Option<&'a YamlValue> {
    map.iter()
        .find(|(candidate, _)| candidate.as_str() == Some(key))
        .map(|(_, value)| value)
}

fn yaml_scalar_string(value: &YamlValue) -> Option<String> {
    let text = match value {
        YamlValue::String(text) => text.trim().to_string(),
        YamlValue::Number(number) => number.to_string(),
        YamlValue::Bool(flag) => flag.to_string(),
        _ => return None,
    };
    (!text.is_empty()).then_some(text)
}

fn yaml_port(value: Option<&YamlValue>) -> Option<u16> {
    match value? {
        YamlValue::Number(number) => number
            .as_u64()
            .and_then(|n| u16::try_from(n).ok())
            .filter(|port| *port > 0),
        YamlValue::String(text) => parse_port_str(text),
        _ => None,
    }
}

fn has_clash_markers(text: &str) -> bool {
    text.lines().any(|line| {
        let trimmed = line.trim_start();
        starts_with_ignore_ascii_case(trimmed, "proxies:")
            || starts_with_ignore_ascii_case(trimmed, "proxy-groups:")
            || starts_with_ignore_ascii_case(trimmed, "proxy-providers:")
    })
}

fn parse_clash_yaml(text: &str) -> NodeParseOutcome {
    let doc: YamlValue = match serde_yaml::from_str(text) {
        Ok(value) => value,
        Err(error) => {
            return NodeParseOutcome {
                format: "clash".into(),
                status: "error".into(),
                error: Some(format!("Clash YAML 解析失败：{}", truncate_error(&error.to_string()))),
                nodes: Vec::new(),
            };
        }
    };
    let Some(map) = doc.as_mapping() else {
        return unsupported("clash", "Clash 配置格式无效（根节点不是映射）");
    };
    let Some(proxies) = yaml_get(map, "proxies") else {
        if yaml_get(map, "proxy-providers").is_some() {
            return unsupported("clash", "仅包含 proxy-providers 外部提供者，未内联节点");
        }
        return unsupported("clash", "Clash 配置中未找到 proxies 节点列表");
    };
    let Some(sequence) = proxies.as_sequence() else {
        return unsupported("clash", "Clash proxies 字段不是节点列表");
    };
    let mut nodes = Vec::new();
    let mut failed = 0usize;
    for (index, item) in sequence.iter().enumerate() {
        let Some(entry) = item.as_mapping() else {
            failed += 1;
            continue;
        };
        let mut name_value: Option<&YamlValue> = None;
        let mut type_value: Option<&YamlValue> = None;
        let mut protocol_value: Option<&YamlValue> = None;
        let mut server_value: Option<&YamlValue> = None;
        let mut address_value: Option<&YamlValue> = None;
        let mut port_value: Option<&YamlValue> = None;
        for (key, value) in entry.iter() {
            match key.as_str() {
                Some("name") => name_value = Some(value),
                Some("type") => type_value = Some(value),
                Some("protocol") => protocol_value = Some(value),
                Some("server") => server_value = Some(value),
                Some("address") => address_value = Some(value),
                Some("port") => port_value = Some(value),
                _ => {}
            }
        }
        let name = name_value.and_then(yaml_scalar_string);
        let protocol = type_value
            .or(protocol_value)
            .and_then(yaml_scalar_string)
            .unwrap_or_default()
            .to_ascii_lowercase();
        let server = server_value
            .or(address_value)
            .and_then(yaml_scalar_string)
            .unwrap_or_default();
        let port = yaml_port(port_value);
        if server.is_empty() && protocol.is_empty() {
            failed += 1;
            continue;
        }
        let name = name.unwrap_or_else(|| {
            if server.is_empty() {
                format!("节点 {}", index + 1)
            } else {
                server.clone()
            }
        });
        let detail_json = serde_json::to_string(item).unwrap_or_else(|_| {
            json!({ "yaml": format!("{item:?}") }).to_string()
        });
        nodes.push(ParsedNode {
            name,
            protocol: if protocol.is_empty() { "unknown".into() } else { protocol },
            server,
            port,
            detail_json,
        });
    }
    finish("clash", nodes, failed, None)
}

fn parse_host_port(raw: &str) -> (String, Option<u16>) {
    let cleaned = raw.trim().trim_matches(['"', '\'']);
    if let Some(rest) = cleaned.strip_prefix('[')
        && let Some((host, tail)) = rest.split_once(']') {
            let port = tail
                .strip_prefix(':')
                .and_then(parse_port_str);
            return (host.trim().to_string(), port);
        }
    if let Some((host, port_raw)) = cleaned.rsplit_once(':')
        && let Some(port) = parse_port_str(port_raw) {
            return (host.trim_matches(['[', ']']).trim().to_string(), Some(port));
        }
    (cleaned.trim_matches(['[', ']']).trim().to_string(), None)
}

fn is_direct_marker(raw: &str) -> bool {
    let value = raw.trim().trim_matches(['"', '\'']);
    value.eq_ignore_ascii_case("direct") || value.eq_ignore_ascii_case("reject")
}

fn parse_ini_nodes(text: &str) -> Option<NodeParseOutcome> {
    enum Section {
        Surge,
        QuantumultX,
    }
    let mut section: Option<Section> = None;
    let mut found = false;
    let mut saw_surge = false;
    let mut saw_qx = false;
    let mut nodes = Vec::new();
    let mut failed = 0usize;

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty()
            || line.starts_with('#')
            || line.starts_with(';')
            || line.starts_with("//")
        {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            if line.eq_ignore_ascii_case("[proxy]") {
                section = Some(Section::Surge);
                found = true;
                saw_surge = true;
            } else if line.eq_ignore_ascii_case("[server_local]") {
                section = Some(Section::QuantumultX);
                found = true;
                saw_qx = true;
            } else {
                section = None;
            }
            continue;
        }
        let Some(kind) = section.as_ref() else {
            continue;
        };
        let Some((left, right)) = line.split_once('=') else {
            continue;
        };
        let left = left.trim().trim_matches(['"', '\'']);
        let right = right.trim();
        if left.is_empty() || right.is_empty() || is_direct_marker(left) || is_direct_marker(right) {
            continue;
        }
        match kind {
            Section::Surge => {
                let parts: Vec<&str> = right.split(',').map(str::trim).collect();
                if parts.len() < 2 || is_direct_marker(parts[0]) {
                    continue;
                }
                let protocol = parts[0].trim_matches(['"', '\'']).to_ascii_lowercase();
                let server = parts[1].trim_matches(['"', '\'']).to_string();
                let port = parts.get(2).and_then(|p| parse_port_str(p));
                if protocol.is_empty() || server.is_empty() {
                    failed += 1;
                }
                let detail = json!({
                    "raw": line,
                    "protocol": protocol,
                    "server": server,
                    "port": port,
                });
                nodes.push(ParsedNode {
                    name: left.to_string(),
                    protocol: if protocol.is_empty() { "unknown".into() } else { protocol },
                    server,
                    port,
                    detail_json: detail.to_string(),
                });
            }
            Section::QuantumultX => {
                let protocol = left.to_ascii_lowercase();
                let parts: Vec<&str> = right.split(',').map(str::trim).collect();
                let first = parts.first().copied().unwrap_or("");
                let (server, port) = parse_host_port(first);
                let tag = parts.iter().skip(1).find_map(|part| {
                    let (key, value) = part.split_once('=')?;
                    key.trim().eq_ignore_ascii_case("tag").then(|| {
                        value.trim().trim_matches(['"', '\'']).to_string()
                    })
                });
                let name = tag.filter(|name| !name.is_empty()).unwrap_or_else(|| {
                    if server.is_empty() {
                        format!("节点 {}", nodes.len() + 1)
                    } else {
                        server.clone()
                    }
                });
                if protocol.is_empty() || server.is_empty() {
                    failed += 1;
                }
                let detail = json!({
                    "raw": line,
                    "protocol": protocol,
                    "server": server,
                    "port": port,
                });
                nodes.push(ParsedNode {
                    name,
                    protocol: if protocol.is_empty() { "unknown".into() } else { protocol },
                    server,
                    port,
                    detail_json: detail.to_string(),
                });
            }
        }
    }
    if !found {
        return None;
    }
    let format = if saw_surge && !saw_qx {
        "surge"
    } else if saw_qx && !saw_surge {
        "quantumult-x"
    } else {
        "ini"
    };
    Some(finish(format, nodes, failed, None))
}

fn parsed_url_name(url: &Url) -> Option<String> {
    url.fragment()
        .map(|fragment| {
            percent_decode_str(fragment)
                .decode_utf8_lossy()
                .trim()
                .to_string()
        })
        .filter(|name| !name.is_empty())
}

fn parse_vmess_uri(line: &str, index: usize) -> Result<ParsedNode, String> {
    let body = line.split_once("://").map(|(_, rest)| rest).unwrap_or("");
    let (payload, fragment) = match body.split_once('#') {
        Some((left, right)) => (left, Some(right)),
        None => (body, None),
    };
    let payload = payload.split('?').next().unwrap_or(payload).trim();
    let decoded = decode_base64_loose(payload).ok_or_else(|| "vmess Base64 解码失败".to_string())?;
    let value: Value = serde_json::from_slice(&decoded)
        .map_err(|e| format!("vmess 节点 JSON 无效：{}", truncate_error(&e.to_string())))?;
    let obj = value
        .as_object()
        .ok_or_else(|| "vmess 节点内容不是对象".to_string())?;
    let server = first_json_str(obj, &["add", "address", "server"])
        .ok_or_else(|| "vmess 节点缺少服务器地址".to_string())?;
    let port = parse_port_value(obj.get("port"))
        .or_else(|| parse_port_value(obj.get("server_port")));
    let name = first_json_str(obj, &["ps", "name", "remark", "remarks"])
        .or_else(|| {
            fragment.and_then(|raw| {
                let decoded = percent_decode_str(raw).decode_utf8_lossy().trim().to_string();
                (!decoded.is_empty()).then_some(decoded)
            })
        })
        .unwrap_or_else(|| {
            if server.is_empty() {
                format!("节点 {}", index + 1)
            } else {
                server.clone()
            }
        });
    let detail_json = serde_json::to_string(&Value::Object(obj.clone())).unwrap_or_else(|_| "{}".into());
    Ok(ParsedNode {
        name,
        protocol: "vmess".into(),
        server,
        port,
        detail_json,
    })
}

fn parse_ssr_uri(line: &str, index: usize) -> Result<ParsedNode, String> {
    let body = line.split_once("://").map(|(_, rest)| rest).unwrap_or("").trim();
    let decoded = decode_base64_loose(body).ok_or_else(|| "ssr Base64 解码失败".to_string())?;
    let text = String::from_utf8_lossy(&decoded);
    let (main, query) = match text.split_once("/?") {
        Some((left, right)) => (left.trim(), Some(right)),
        None => match text.split_once('?') {
            Some((left, right)) => (left.trim(), Some(right)),
            None => (text.trim(), None),
        },
    };
    let (server, rest_parts): (String, Vec<&str>) = if let Some(after_bracket) = main.strip_prefix('[') {
        let Some((host, tail)) = after_bracket.split_once("]:") else {
            return Err("ssr 节点格式无效".into());
        };
        (host.trim().to_string(), tail.splitn(5, ':').collect())
    } else {
        let parts: Vec<&str> = main.splitn(6, ':').collect();
        if parts.len() < 6 {
            return Err("ssr 节点格式无效".into());
        }
        (parts[0].trim().to_string(), parts[1..].to_vec())
    };
    if rest_parts.len() < 5 {
        return Err("ssr 节点格式无效".into());
    }
    if server.is_empty() {
        return Err("ssr 节点缺少服务器地址".into());
    }
    let port = parse_port_str(rest_parts[0]);
    let remarks = query.and_then(|query| {
        query.split('&').find_map(|pair| {
            let (key, value) = pair.split_once('=')?;
            key.trim().eq_ignore_ascii_case("remarks").then_some(value.trim())
        })
    }).and_then(|encoded| {
        decode_base64_loose(encoded).map(|bytes| {
            String::from_utf8_lossy(&bytes).trim().to_string()
        })
    }).filter(|name| !name.is_empty());
    let name = remarks.unwrap_or_else(|| {
        if server.is_empty() {
            format!("节点 {}", index + 1)
        } else {
            server.clone()
        }
    });
    let detail = json!({
        "uri": line,
        "protocol": rest_parts[1],
        "method": rest_parts[2],
        "obfs": rest_parts[3],
        "server": server,
        "port": port,
    });
    Ok(ParsedNode {
        name,
        protocol: "ssr".into(),
        server,
        port,
        detail_json: detail.to_string(),
    })
}

fn parse_ss_uri(line: &str, index: usize) -> Result<ParsedNode, String> {
    if let Ok(url) = Url::parse(line) {
        let server = url
            .host_str()
            .map(|host| host.trim_matches(['[', ']']).to_string())
            .unwrap_or_default();
        if !server.is_empty() && (url.port().is_some() || !url.username().is_empty()) {
            let name = parsed_url_name(&url).unwrap_or_else(|| {
                if server.is_empty() {
                    format!("节点 {}", index + 1)
                } else {
                    server.clone()
                }
            });
            let detail = json!({
                "uri": line,
                "server": server,
                "port": url.port(),
            });
            return Ok(ParsedNode {
                name,
                protocol: "ss".into(),
                server,
                port: url.port(),
                detail_json: detail.to_string(),
            });
        }
    }
    let body = line.split_once("://").map(|(_, rest)| rest).unwrap_or("");
    let (main, fragment) = match body.split_once('#') {
        Some((left, right)) => (left, Some(right)),
        None => (body, None),
    };
    let main = main.split('?').next().unwrap_or(main).trim();
    let decoded = decode_base64_loose(main).ok_or_else(|| "ss 节点 Base64 解码失败".to_string())?;
    let text = String::from_utf8_lossy(&decoded);
    let (credentials, host_part) = text
        .rsplit_once('@')
        .ok_or_else(|| "ss 节点缺少服务器地址".to_string())?;
    let (server, port) = parse_host_port(host_part);
    if server.is_empty() {
        return Err("ss 节点缺少服务器地址".into());
    }
    let method = credentials
        .split_once(':')
        .map(|(method, _)| method.trim().to_string())
        .filter(|method| !method.is_empty());
    let name = fragment
        .map(|raw| percent_decode_str(raw).decode_utf8_lossy().trim().to_string())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| server.clone());
    let detail = json!({
        "uri": line,
        "method": method,
        "server": server,
        "port": port,
    });
    Ok(ParsedNode {
        name,
        protocol: "ss".into(),
        server,
        port,
        detail_json: detail.to_string(),
    })
}

fn parse_generic_uri(line: &str, index: usize) -> Result<ParsedNode, String> {
    let url = Url::parse(line).map_err(|e| format!("节点链接解析失败：{}", truncate_error(&e.to_string())))?;
    let scheme = url.scheme().to_ascii_lowercase();
    let protocol = match scheme.as_str() {
        "hy2" => "hysteria2".to_string(),
        other => other.to_string(),
    };
    let server = url
        .host_str()
        .map(|host| host.trim_matches(['[', ']']).trim().to_string())
        .filter(|host| !host.is_empty())
        .ok_or_else(|| "节点链接缺少服务器地址".to_string())?;
    let port = url.port();
    let name = parsed_url_name(&url).unwrap_or_else(|| {
        if server.is_empty() {
            format!("节点 {}", index + 1)
        } else {
            server.clone()
        }
    });
    let detail = json!({
        "uri": line,
        "protocol": protocol,
        "server": server,
        "port": port,
    });
    Ok(ParsedNode {
        name,
        protocol,
        server,
        port,
        detail_json: detail.to_string(),
    })
}

fn parse_uri_line(line: &str, index: usize) -> Result<ParsedNode, String> {
    let lower = line.to_ascii_lowercase();
    let scheme = lower.split_once("://").map(|(scheme, _)| scheme).unwrap_or("");
    match scheme {
        "vmess" => parse_vmess_uri(line, index),
        "ssr" => parse_ssr_uri(line, index),
        "ss" => parse_ss_uri(line, index),
        _ => parse_generic_uri(line, index),
    }
}

fn fallback_uri_node(line: &str, index: usize) -> ParsedNode {
    let lower = line.to_ascii_lowercase();
    let protocol = lower
        .split_once("://")
        .map(|(scheme, _)| scheme.to_string())
        .unwrap_or_else(|| "unknown".into());
    let name = line
        .split_once('#')
        .map(|(_, fragment)| percent_decode_str(fragment).decode_utf8_lossy().trim().to_string())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| format!("节点 {}", index + 1));
    ParsedNode {
        name,
        protocol,
        server: String::new(),
        port: None,
        detail_json: json!({ "uri": line }).to_string(),
    }
}

fn parse_uri_lines(text: &str, format: &str) -> NodeParseOutcome {
    let mut nodes = Vec::new();
    let mut failed = 0usize;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || !is_subscription_link_line(line) {
            continue;
        }
        match parse_uri_line(line, nodes.len()) {
            Ok(node) => nodes.push(node),
            Err(_) => {
                failed += 1;
                nodes.push(fallback_uri_node(line, nodes.len()));
            }
        }
    }
    finish(format, nodes, failed, None)
}

fn parse_content(trimmed: &str, depth: usize) -> NodeParseOutcome {
    if (trimmed.starts_with('{') || trimmed.starts_with('['))
        && let Ok(value) = serde_json::from_str::<Value>(trimmed)
            && let Some(outcome) = parse_json_document(&value) {
                return outcome;
            }
    if has_clash_markers(trimmed) {
        return parse_clash_yaml(trimmed);
    }
    if let Some(outcome) = parse_ini_nodes(trimmed) {
        return outcome;
    }
    if trimmed.lines().any(is_subscription_link_line) {
        return parse_uri_lines(trimmed, "uri-list");
    }
    if depth == 0 && (16..=512 * 1024).contains(&trimmed.len())
        && let Some(decoded) = decode_base64_loose(trimmed) {
            let decoded_text = String::from_utf8_lossy(&decoded);
            let decoded_trimmed = decoded_text.trim();
            if !decoded_trimmed.is_empty() && decoded_trimmed != trimmed {
                let inner = parse_content(decoded_trimmed, depth + 1);
                if inner.format != "unknown" {
                    return NodeParseOutcome {
                        format: if inner.format.is_empty() {
                            "base64".into()
                        } else {
                            format!("base64-{}", inner.format)
                        },
                        ..inner
                    };
                }
            }
        }
    NodeParseOutcome {
        format: "unknown".into(),
        status: "unsupported".into(),
        error: Some("未能识别的订阅格式（原始响应仍已保存）".into()),
        nodes: Vec::new(),
    }
}

/// 解析订阅响应正文为节点列表；无论解析结果如何，调用方都应保留原始响应。
pub fn parse_subscription_nodes(body: &[u8], content_type: Option<&str>) -> NodeParseOutcome {
    if body.is_empty() {
        return unsupported("unknown", "响应内容为空");
    }
    if content_type.is_some_and(|value| contains_ignore_ascii_case(value, "text/html")) {
        return unsupported("html", "HTML 页面不是订阅配置");
    }
    let text = String::from_utf8_lossy(body);
    let trimmed = text.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return unsupported("unknown", "响应内容为空");
    }
    if starts_with_ignore_ascii_case(trimmed, "<!doctype html")
        || starts_with_ignore_ascii_case(trimmed, "<html")
    {
        return unsupported("html", "HTML 页面不是订阅配置");
    }
    parse_content(trimmed, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_base64(bytes: &[u8]) -> String {
        const TABLE: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let b0 = chunk[0] as u32;
            let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
            let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
            let triple = (b0 << 16) | (b1 << 8) | b2;
            out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
            out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
            if chunk.len() > 1 {
                out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
            } else {
                out.push('=');
            }
            if chunk.len() > 2 {
                out.push(TABLE[(triple & 0x3f) as usize] as char);
            } else {
                out.push('=');
            }
        }
        out
    }

    #[test]
    fn parses_clash_yaml_nodes() {
        let body = b"proxies:\n  - name: \"HK 01\"\n    type: vmess\n    server: hk.example.com\n    port: 443\n    uuid: test\n  - name: JP 02\n    type: trojan\n    server: jp.example.com\n    port: 8443\n";
        let outcome = parse_subscription_nodes(body, Some("text/yaml"));
        assert_eq!(outcome.status, "ok");
        assert_eq!(outcome.format, "clash");
        assert_eq!(outcome.nodes.len(), 2);
        assert_eq!(outcome.nodes[0].name, "HK 01");
        assert_eq!(outcome.nodes[0].protocol, "vmess");
        assert_eq!(outcome.nodes[0].server, "hk.example.com");
        assert_eq!(outcome.nodes[0].port, Some(443));
        assert!(outcome.nodes[0].detail_json.contains("hk.example.com"));
        assert_eq!(outcome.nodes[1].protocol, "trojan");
        assert_eq!(outcome.nodes[1].port, Some(8443));
    }

    #[test]
    fn parses_sing_box_outbounds_and_filters_builtin_nodes() {
        let body = json!({
            "outbounds": [
                { "tag": "direct", "type": "direct" },
                { "tag": "select", "type": "selector", "outbounds": ["n1"] },
                { "tag": "HK-Sing", "type": "vmess", "server": "hk.example.com", "server_port": 443 },
                { "tag": "JP-Vless", "type": "vless", "server": "jp.example.com", "server_port": 8443 }
            ]
        })
        .to_string();
        let outcome = parse_subscription_nodes(body.as_bytes(), Some("application/json"));
        assert_eq!(outcome.status, "ok");
        assert_eq!(outcome.format, "sing-box");
        assert_eq!(outcome.nodes.len(), 2);
        assert_eq!(outcome.nodes[0].name, "HK-Sing");
        assert_eq!(outcome.nodes[0].protocol, "vmess");
        assert_eq!(outcome.nodes[1].port, Some(8443));
    }

    #[test]
    fn parses_surge_and_quantumult_x_ini_sections() {
        let surge = b"[Proxy]\nHK = vmess, hk.example.com, 443, username=test\nDirect = direct\n";
        let outcome = parse_subscription_nodes(surge, Some("text/plain"));
        assert_eq!(outcome.format, "surge");
        assert_eq!(outcome.status, "ok");
        assert_eq!(outcome.nodes.len(), 1);
        assert_eq!(outcome.nodes[0].name, "HK");
        assert_eq!(outcome.nodes[0].protocol, "vmess");
        assert_eq!(outcome.nodes[0].server, "hk.example.com");
        assert_eq!(outcome.nodes[0].port, Some(443));

        let qx = b"[server_local]\nshadowsocks=jp.example.com:8388, method=aes-128-gcm, tag=JP QX\n";
        let outcome = parse_subscription_nodes(qx, Some("text/plain"));
        assert_eq!(outcome.format, "quantumult-x");
        assert_eq!(outcome.nodes.len(), 1);
        assert_eq!(outcome.nodes[0].name, "JP QX");
        assert_eq!(outcome.nodes[0].protocol, "shadowsocks");
        assert_eq!(outcome.nodes[0].server, "jp.example.com");
        assert_eq!(outcome.nodes[0].port, Some(8388));
    }

    #[test]
    fn parses_plain_and_base64_uri_links() {
        let vmess_json = json!({
            "v": "2",
            "ps": "VMess Node",
            "add": "vm.example.com",
            "port": "443",
            "id": "00000000-0000-0000-0000-000000000000"
        })
        .to_string();
        let vmess = format!("vmess://{}", encode_base64(vmess_json.as_bytes()));
        let links = format!(
            "{}\nvless://uuid@vl.example.com:8443?security=tls#Vless%20Node\ntrojan://pass@tr.example.com:443#Trojan%20Node\n",
            vmess
        );
        let outcome = parse_subscription_nodes(links.as_bytes(), Some("text/plain"));
        assert_eq!(outcome.format, "uri-list");
        assert_eq!(outcome.status, "ok");
        assert_eq!(outcome.nodes.len(), 3);
        assert_eq!(outcome.nodes[0].name, "VMess Node");
        assert_eq!(outcome.nodes[0].protocol, "vmess");
        assert_eq!(outcome.nodes[0].server, "vm.example.com");
        assert_eq!(outcome.nodes[0].port, Some(443));
        assert_eq!(outcome.nodes[1].name, "Vless Node");
        assert_eq!(outcome.nodes[1].port, Some(8443));
        assert_eq!(outcome.nodes[2].name, "Trojan Node");
        assert_eq!(outcome.nodes[2].protocol, "trojan");

        let encoded = encode_base64(links.as_bytes());
        let outcome = parse_subscription_nodes(encoded.as_bytes(), Some("text/plain"));
        assert_eq!(outcome.format, "base64-uri-list");
        assert_eq!(outcome.status, "ok");
        assert_eq!(outcome.nodes.len(), 3);
    }

    #[test]
    fn reports_unsupported_content_without_losing_raw_body() {
        let html = parse_subscription_nodes(b"<!doctype html><html>blocked</html>", Some("text/html"));
        assert_eq!(html.status, "unsupported");
        assert!(html.nodes.is_empty());

        let provider_only = parse_subscription_nodes(
            b"proxy-providers:\n  main:\n    type: file\n    path: ./x.yaml\n",
            Some("text/yaml"),
        );
        assert_eq!(provider_only.format, "clash");
        assert_eq!(provider_only.status, "unsupported");
        assert!(provider_only.error.unwrap_or_default().contains("proxy-providers"));
    }

    #[test]
    fn parses_legacy_shadowsocks_and_ssr_links() {
        let ss = format!(
            "ss://{}#Legacy%20SS",
            encode_base64(b"aes-256-gcm:secret@ss.example.com:8388")
        );
        let outcome = parse_subscription_nodes(ss.as_bytes(), Some("text/plain"));
        assert_eq!(outcome.status, "ok");
        assert_eq!(outcome.nodes[0].name, "Legacy SS");
        assert_eq!(outcome.nodes[0].server, "ss.example.com");
        assert_eq!(outcome.nodes[0].port, Some(8388));

        let ssr_body = encode_base64(
            b"ssr.example.com:443:origin:aes-256-cfb:plain:YWVzLTI1Ni1jZmI6cGFzcw/?remarks=TGFiZWw",
        );
        let ssr = format!("ssr://{}", ssr_body);
        let outcome = parse_subscription_nodes(ssr.as_bytes(), Some("text/plain"));
        assert_eq!(outcome.status, "ok");
        assert_eq!(outcome.nodes[0].protocol, "ssr");
        assert_eq!(outcome.nodes[0].server, "ssr.example.com");
        assert_eq!(outcome.nodes[0].port, Some(443));
    }
}
