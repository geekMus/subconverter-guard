use crate::guard::validate_blacklist_pattern;
use crate::models::BlacklistType;
use crate::net_guard::{is_direct_link_scheme, validate_forward_targets};
use crate::nodes::parse_subscription_nodes;
use crate::parser::{
    classify_upstream_response, extract_node_count, parse_subscription_request,
    parse_subscription_userinfo, rewrite_auto_target_query,
};

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, limit: usize) -> usize {
        if limit == 0 {
            return 0;
        }
        (self.next_u64() as usize) % limit
    }

    fn byte(&mut self) -> u8 {
        (self.next_u64() & 0xff) as u8
    }
}

const URL_SEEDS: &[&str] = &[
    "http://127.0.0.1/sub",
    "http://169.254.169.254/latest/meta-data",
    "http://100.100.100.200/latest/meta-data",
    "http://[::1]/sub",
    "http://[::ffff:127.0.0.1]/sub",
    "http://localhost/sub",
    "https://sub.example.com/api/v1/subscribe?token=abc",
    "https://[2606:4700:4700::1111]/sub",
    "file:///etc/passwd",
    "vmess://example",
    "data:text/plain,abc",
];

fn mutate(seed: &str, rng: &mut Rng) -> String {
    let mut bytes = seed.as_bytes().to_vec();
    let operations = 1 + rng.below(6);
    for _ in 0..operations {
        match rng.below(4) {
            0 if !bytes.is_empty() => {
                let index = rng.below(bytes.len());
                bytes[index] = rng.byte();
            }
            1 => {
                let index = rng.below(bytes.len() + 1);
                bytes.insert(index, rng.byte());
            }
            2 if !bytes.is_empty() => {
                let index = rng.below(bytes.len());
                bytes.remove(index);
            }
            _ => {
                let cut = rng.below(bytes.len() + 1);
                bytes.truncate(cut);
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[test]
fn fuzz_url_guard_and_forward_targets_never_panic() {
    let mut rng = Rng::new(0x5eed_1234_abcd_9876);
    for iteration in 0..1200 {
        let seed = URL_SEEDS[iteration % URL_SEEDS.len()];
        let candidate = if iteration % 5 == 0 {
            // Random raw bytes, including invalid UTF-8 boundaries.
            let len = rng.below(48);
            let bytes: Vec<u8> = (0..len).map(|_| rng.byte()).collect();
            String::from_utf8_lossy(&bytes).into_owned()
        } else {
            mutate(seed, &mut rng)
        };
        let _ = is_direct_link_scheme(&candidate);
        let _ = validate_forward_targets(std::slice::from_ref(&candidate), "", crate::net_guard::OutboundPolicy::PublicOnly);
        let _ = validate_forward_targets(&[], &candidate, crate::net_guard::OutboundPolicy::AllowPrivate);
        if let Ok(url) = url::Url::parse(&candidate) {
            let _ = crate::net_guard::validate_url_syntax(&url, crate::net_guard::OutboundPolicy::PublicOnly);
            let _ = crate::net_guard::validate_url_syntax(&url, crate::net_guard::OutboundPolicy::AllowPrivate);
        }
    }
}

#[test]
fn fuzz_subscription_parsers_and_blacklist_validation_never_panic() {
    let mut rng = Rng::new(0x0ddc_0ffe_e1e1_2026);
    let content_types = [
        None,
        Some("application/json"),
        Some("text/yaml"),
        Some("text/html; charset=utf-8"),
        Some("application/octet-stream"),
    ];
    let query_seeds = [
        "target=clash&url=https%3A%2F%2Fsub.example.com%2Fsub&config=https%3A%2F%2Fcfg.example.com%2Fa.ini",
        "target=singbox&url=ss%3A%2F%2Fabc%40example.com%3A8388%23node",
        "url=http%3A%2F%2F127.0.0.1%2Fsub%7Chttp%3A%2F%2F169.254.169.254%2Flatest",
        "target=auto&name=abc&token=xyz",
    ];
    let node_seeds: &[&[u8]] = &[
        b"proxies:\n  - name: A\n    type: ss\n    server: example.com\n    port: 8388\n    cipher: aes-128-gcm\n    password: secret\n",
        b"dm1lc3M6Ly9leGFtcGxl",
        b"trojan://secret@example.com:443?sni=example.com#node",
        b"not a subscription",
    ];
    for iteration in 0..1200 {
        let query_seed = query_seeds[iteration % query_seeds.len()];
        let mut query = mutate(query_seed, &mut rng);
        for _ in 0..rng.below(4) {
            let key = ["target", "url", "config", "name", "%", "token", "ver"][rng.below(7)];
            let value = mutate("http://127.0.0.1/sub", &mut rng);
            let sep = if query.contains('?') || query.contains('&') { '&' } else { '?' };
            query.push(sep);
            query.push_str(key);
            query.push('=');
            query.push_str(&url::form_urlencoded::byte_serialize(value.as_bytes()).collect::<String>());
        }
        let parsed = parse_subscription_request("/sub", &query);
        let _ = rewrite_auto_target_query(&query, &mutate("Mozilla/5.0", &mut rng));
        let _ = classify_upstream_response(
            200,
            &[("subscription-userinfo".into(), "upload=1; download=2; total=3; expire=4".into())],
            query.as_bytes(),
        );
        let _ = extract_node_count(&[], query.as_bytes());
        let _ = parse_subscription_userinfo(Some(&query));
        assert!(parsed.sub_urls.len() < 128);

        let seed = node_seeds[iteration % node_seeds.len()];
        let mut body = seed.to_vec();
        for _ in 0..rng.below(24) {
            let action = rng.below(3);
            match action {
                0 if !body.is_empty() => {
                    let index = rng.below(body.len());
                    body[index] = rng.byte();
                }
                1 => body.push(rng.byte()),
                _ if !body.is_empty() => {
                    let index = rng.below(body.len());
                    body.remove(index);
                }
                _ => {}
            }
        }
        let _ = parse_subscription_nodes(&body, content_types[rng.below(content_types.len())]);

        let pattern = mutate("https://example.com/PATH?q=1", &mut rng);
        for rule_type in [
            BlacklistType::Ip,
            BlacklistType::Cidr,
            BlacklistType::Domain,
            BlacklistType::Url,
            BlacklistType::SubId,
            BlacklistType::Ua,
        ] {
            let _ = validate_blacklist_pattern(rule_type, &pattern);
        }
    }
}
