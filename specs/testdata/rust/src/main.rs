// The spec guest keeps using deprecated SDK APIs on purpose, since the
// hostcalls behind them still need coverage.
#![allow(deprecated)]

use fastly::{Request, Response, Body, Error};
use fastly::http::{Method, StatusCode};
use fastly::experimental::uap_parse;
use fastly::geo::geo_lookup;
use serde_json;

const BACKEND: &str = "backend";

#[fastly::main]
fn main(mut req: Request) -> Result<Response, Error> {
    match (req.get_method(), req.get_url().path()) {
        (&Method::GET, "/simple-response") => Ok(Response::new()
            .with_status(200)
            .with_body("Hello, world!")
        ),

        (&Method::GET, "/no-body") => Ok(Response::new()
            .with_status(StatusCode::NO_CONTENT)
        ),

        (&Method::GET, "/user-agent") => {
            let ua = req.get_header("user-agent");
            let result = match ua {
                Some(inner) => {
                    uap_parse(inner.to_str()?)
                },
                None => uap_parse(""),
            };
            let s = match result {
                Ok((family, major, minor, patch)) => {
                    format!("{} {}.{}.{}",
                            family,
                            major.unwrap_or("0".to_string()),
                            minor.unwrap_or("0".to_string()),
                            patch.unwrap_or("0".to_string())
                    )
                },
                Err(_) => { "error".to_string() },
            };
            Ok(Response::new()
               .with_status(200)
               .with_body(s)
            )
        },

        (&Method::GET, "/append-header") => {
            req.set_header("test-header", "test-value");
            Ok(req.send(BACKEND)?)
        },

        (&Method::GET, "/append-body") => {
            let mut rv = Response::from_body("original\n");
            rv.append_body(Body::from("appended"));
            Ok(rv)
        },

        (&Method::GET, path) if path.starts_with("/proxy") => {
            Ok(req.send(BACKEND)?)
        },

        // Reports the backend's reason phrase, and the phrase of a new response before and after a status change.
        (&Method::GET, "/reason-phrase") => {
            let backend = req.with_pass(true).send(BACKEND)?;
            let phrase = backend.get_reason_phrase(64)?;
            let needed = backend.get_reason_phrase(0).err().map(|e| e.needed_buf_size);
            let mut synthetic = Response::new();
            let fresh = synthetic.get_reason_phrase_lossy(64)?;
            synthetic.set_status(StatusCode::PAYLOAD_TOO_LARGE);
            let after_status = synthetic.get_reason_phrase_lossy(64)?;
            Ok(Response::from_body(serde_json::json!({
                "backend": phrase,
                "needed": needed,
                "fresh": fresh,
                "after_status": after_status,
            }).to_string()))
        },

        (&Method::GET, "/panic!") => {
            panic!("you told me to");
        },

        (&Method::GET, "/geo") => {
            let ip = req.get_client_ip_addr();
            if ip.is_none() {
                return Ok(Response::from_status(500));
            }
            let geodata = geo_lookup(ip.unwrap()).unwrap();
            Ok(Response::new()
                .with_status(200)
                .with_body(
                    serde_json::json!({
                        "as_name": geodata.as_name(),
                    }).to_string()
                )
            )
        },

        (&Method::GET, "/log") => {
            use std::io::Write;
            use fastly::log::Endpoint;
            let mut endpoint = Endpoint::from_name("default");
            writeln!(endpoint, "Hello from fastlike!").unwrap();
            Ok(Response::from_status(StatusCode::NO_CONTENT))
        },

        (&Method::GET, path) if path.starts_with("/dictionary") => {
            // open the dictionary and get the key specified in the path
            let parts: Vec<&str> = path[1..].split("/").collect();
            let (name, key) = (parts[1], parts[2]);
            use fastly::Dictionary;
            let dict = Dictionary::open(name);
            let value = dict.get(key).unwrap();
            Ok(Response::new().with_status(200).with_body(value))
        },

        (&Method::GET, "/core-cache") => Ok(Response::from_body(core_cache_states()?)),

        // The SDK panics when one of these is not set.
        (&Method::GET, "/service-details") => {
            use fastly::compute_runtime::*;
            Ok(Response::from_body(format!(
                "{} {} {} {} {} {} {} {} {}",
                service_id(), service_version(), customer_id(), namespace_id(), hostname(),
                pop(), region(), cache_generation(), is_staging()
            )))
        },

        (&Method::GET, "/simple-cache") => Ok(Response::from_body(simple_cache_states()?)),

        // Fills the core cache with a backend body, and returns before the
        // backend is done sending it.
        (&Method::GET, "/cache-fill") => {
            use fastly::cache::core::{insert, CacheKey};
            let resp = Request::get("http://origin/fill").with_pass(true).send(BACKEND)?;
            let mut body = insert(CacheKey::from_static(b"filled"), std::time::Duration::from_secs(60)).execute()?;
            body.append(resp.into_body());
            body.finish()?;
            Ok(Response::from_status(StatusCode::NO_CONTENT))
        },

        (&Method::GET, "/cache-read") => {
            use fastly::cache::core::{lookup, CacheKey};
            match lookup(CacheKey::from_static(b"filled")).execute()? {
                Some(found) => Ok(Response::from_body(found.to_stream()?)),
                None => Ok(Response::from_status(StatusCode::NOT_FOUND)),
            }
        },

        (&Method::GET, "/backend-timeouts") => Ok(Response::from_body(backend_timeouts()?)),

        // The origin waits for what the guest logs after the hand-over.
        // Exiting keeps #[fastly::main] from sending a second response.
        (&Method::GET, "/pending-handoff") => {
            use fastly::http::request::PendingResponseKind;
            use std::io::Write;
            let mut pending = Request::get("http://origin/handoff").with_pass(true).send_async(BACKEND)?;
            pending.set_response_header("x-handoff", "response", PendingResponseKind::Response);
            pending.set_response_header("x-handoff", "error", PendingResponseKind::Error);
            pending.send_to_client()?;
            writeln!(fastly::log::Endpoint::from_name("handoff"), "handed over").unwrap();
            std::process::exit(0);
        },

        // The origin only answers once the client got the first chunk.
        (&Method::GET, "/stream-handoff") => {
            use std::io::Write;
            let mut body = Response::from_status(StatusCode::OK).stream_to_client();
            body.write_all(b"first,")?;
            body.flush()?;
            let rest = Request::get("http://origin/rest").with_pass(true).send(BACKEND)?;
            body.append(rest.into_body());
            body.finish()?;
            std::process::exit(0);
        },

        (&Method::GET, "/early-hints") => {
            Response::from_status(StatusCode::from_u16(103)?)
                .with_header("link", "</style.css>; rel=preload; as=style")
                .send_to_client();
            Ok(Response::from_body("final"))
        },

        (&Method::GET, "/panic-after-send") => {
            Response::from_body("sent").send_to_client();
            panic!("after sending the response");
        },

        (&Method::GET, "/stream-unfinished") => {
            use std::io::Write;
            let mut body = Response::from_status(StatusCode::OK).stream_to_client();
            body.write_all(b"partial")?;
            body.flush()?;
            drop(body);
            std::process::exit(0);
        },

        _ => Ok(Response::new()
            .with_status(404)
            .with_body("The page you requested could not be found")
        ),
    }
}

// Reports what the timeout getters return for dynamic and shield backends.
fn backend_timeouts() -> Result<String, Error> {
    use fastly::shielding::Shield;
    use fastly::Backend;
    use std::time::Duration;

    let describe = |label: &str, backend: &Backend| {
        format!(
            "{label}: {} connect={} first_byte={} between_bytes={}",
            backend.name(),
            backend.get_connect_timeout().as_millis(),
            backend.get_first_byte_timeout().as_millis(),
            backend.get_between_bytes_timeout().as_millis()
        )
    };
    let status = |status| Error::msg(format!("{status:?}"));
    let mut out = Vec::new();

    let unset = Backend::builder("unset", "origin.example.org").finish()?;
    out.push(describe("unset", &unset));
    let explicit = Backend::builder("explicit", "origin.example.org")
        .connect_timeout(Duration::from_millis(2500))
        .first_byte_timeout(Duration::ZERO)
        .between_bytes_timeout(Duration::from_secs(5))
        .finish()?;
    out.push(describe("explicit", &explicit));

    let shield = Shield::new("site").map_err(status)?;
    out.push(describe("shield", &shield.encrypted_backend().map_err(status)?));
    let overridden = shield.with_first_byte_timeout(Duration::from_secs(5));
    out.push(describe("shield with a first-byte timeout", &overridden.encrypted_backend().map_err(status)?));

    Ok(out.join("\n"))
}

// Reports what the simple cache API returns before and after inserts and purges.
fn simple_cache_states() -> Result<String, Error> {
    use fastly::cache::simple::{get, get_or_set, get_or_set_with, purge, purge_with_opts, CacheEntry, PurgeOptions};
    use std::time::Duration;

    let ttl = Duration::from_secs(60);
    let read = |key: &'static str| get(key).map(|body| body.map(Body::into_string));
    let mut out = vec![format!("missing: {:?}", read("key")?)];

    let failed = get_or_set_with("key", || Err(Error::msg("no value")));
    out.push(format!("failed set: {} then {:?}", failed.unwrap_err(), read("key")?));

    out.push(format!("set: {}", get_or_set("key", "first", ttl)?.into_string()));
    let kept = get_or_set_with("key", || panic!("the key is already set"))?;
    out.push(format!("set again: {:?} then {:?}", kept.map(Body::into_string), read("key")?));

    get_or_set("other", "untouched", ttl)?;
    purge("key")?;
    out.push(format!("purged: {:?}", read("key")?));
    get_or_set("key", "second", ttl)?;
    purge_with_opts("key", PurgeOptions::global_scope())?;
    out.push(format!("purged globally: {:?}", read("key")?));
    out.push(format!("other key: {:?}", read("other")?));

    let entry = || Ok(CacheEntry { value: "short".into(), ttl: Duration::from_millis(20) });
    get_or_set_with("short", entry)?;
    std::thread::sleep(Duration::from_millis(40));
    out.push(format!("expired: {:?}", read("short")?));

    Ok(out.join("\n"))
}

// Reports what the core cache API sees for objects of various ages.
fn core_cache_states() -> Result<String, Error> {
    use fastly::cache::core::{insert, lookup, CacheKey, Transaction};
    use std::io::Write;
    use std::time::Duration;

    let minute = Duration::from_secs(60);
    let store = |key: &'static str, initial_age: Duration, swr: Duration| -> Result<(), Error> {
        let mut body = insert(CacheKey::from_static(key.as_bytes()), minute)
            .initial_age(initial_age)
            .stale_while_revalidate(swr)
            .execute()?;
        body.write_all(key.as_bytes())?;
        body.finish()?;
        Ok(())
    };
    let describe = |tx: &Transaction| {
        format!(
            "found={} stale={} must_insert={} must_insert_or_update={}",
            tx.found().is_some(),
            tx.found().is_some_and(|found| found.is_stale()),
            tx.must_insert(),
            tx.must_insert_or_update()
        )
    };
    let mut out = Vec::new();

    store("fresh", Duration::ZERO, Duration::ZERO)?;
    let found = lookup(CacheKey::from_static(b"fresh")).execute()?;
    out.push(format!(
        "fresh: found={} stale_while_revalidate={:?}",
        found.is_some(),
        found.map(|found| found.stale_while_revalidate())
    ));

    // Handles keep their lookup's hit count, and complete objects report a
    // length.
    let mut body = insert(CacheKey::from_static(b"unsized"), minute).execute()?;
    body.write_all(b"0123456789")?;
    body.finish()?;
    let first = lookup(CacheKey::from_static(b"unsized")).execute()?;
    let second = lookup(CacheKey::from_static(b"unsized")).execute()?;
    out.push(format!(
        "snapshot: first_hits={:?} second_hits={:?} length={:?}",
        first.as_ref().map(|found| found.hits()),
        second.as_ref().map(|found| found.hits()),
        first.as_ref().map(|found| found.known_length())
    ));

    store("expired", 2 * minute, Duration::ZERO)?;
    let found = lookup(CacheKey::from_static(b"expired")).execute()?;
    out.push(format!("expired lookup: found={}", found.is_some()));
    let tx = Transaction::lookup(CacheKey::from_static(b"expired")).execute()?;
    out.push(format!("expired transaction: {}", describe(&tx)));
    tx.cancel_insert_or_update()?;

    store("stale", Duration::from_secs(90), minute)?;
    let leader = Transaction::lookup(CacheKey::from_static(b"stale")).execute()?;
    out.push(format!("stale transaction: {}", describe(&leader)));
    let follower = Transaction::lookup(CacheKey::from_static(b"stale")).execute()?;
    out.push(format!("stale second transaction: {}", describe(&follower)));
    leader.cancel_insert_or_update()?;

    Ok(out.join("\n"))
}
