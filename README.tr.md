[English](README.md) | Türkçe

# httpprefer

[![CI](https://github.com/yilmazmurad/httpprefer/actions/workflows/ci.yml/badge.svg)](https://github.com/yilmazmurad/httpprefer/actions/workflows/ci.yml)
![MSRV](https://img.shields.io/badge/MSRV-1.85-blue)
![Lisans: MIT](https://img.shields.io/badge/lisans-MIT-green)

**Rust için [RFC 7240](https://www.rfc-editor.org/rfc/rfc7240) `Prefer` / `Preference-Applied` HTTP başlıkları**: bağımlılıksız bir ayrıştırıcı ve isteğe bağlı `http`, Tower ve Axum entegrasyonu.

```http
PATCH /items/7 HTTP/1.1
Prefer: return=minimal

HTTP/1.1 204 No Content
Preference-Applied: return=minimal
Vary: Prefer
```

## Neden? (Doldurduğu boşluk)

`Prefer` başlığı OData, PostgREST/Supabase, Microsoft Graph, FHIR sunucuları, Azure ve pek çok REST API'de kullanılıyor. İstemci bununla *"gövdeyi geri gönderme"*, *"202 dön, işi arka planda yap"*, *"en fazla 10 sn beklerim"* ya da *"geçersiz girdide katı ol"* diyebiliyor.

Ama Rust ekosisteminde **bunun için bir crate yok**. `headers` crate'inde `Prefer` tipi bulunmuyor. crates.io'da `prefer`, `rfc7240`, `preference-applied`, `respond-async` ve `return=minimal` aramaları (2026-11-29) yalnızca ilgisiz crate'ler (config yükleyiciler, bir DNS ayrıştırıcı) ya da `Prefer: return=minimal` değerini sabit metin olarak gönderen API istemcileri getiriyor. Bu yüzden her sunucu başlığı elle `,` ile bölüyor; bu da tırnaklı değerlerde, parametrelerde, tekrar eden tercihlerde ve birden çok başlık satırında bozuluyor.

`httpprefer` grameri doğru şekilde uyguluyor. Sunucu tarafında gereken `Preference-Applied` ve `Vary: Prefer` işlerini de küçük bir Tower katmanıyla hallediyor.

## Özellikler

- `Prefer` için **spesifikasyona uygun, hoşgörülü ayrıştırıcı** (RFC 7240 §2): token'lar, kaçış karakterli tırnaklı değerler, parametreler (`respond-async; wait=10`), `=` etrafındaki boşluklar, boş liste elemanları, birden çok başlık satırı.
  - Adlarda büyük/küçük harf ayrımı yok, boş değer "değer yok" sayılıyor, **ilk geçen kazanıyor**, bozuk elemanlar atlanıyor (hata fırlatılmıyor).
- Tüm RFC 7240 tercihleri için **tipli erişimciler**: `return_kind()` → `Return::{Minimal, Representation}`, `respond_async()`, `wait()` → `Duration` (ayrıca `wait_capped`), `handling()` → `Handling::{Strict, Lenient}`. Özel tercihler için `get("ozel-tercih")`.
- **`PreferenceApplied`** hem oluşturucu hem ayrıştırıcı (sunucu yazar, istemci okur). Gerektiğinde değerleri doğru şekilde tırnak içine alır.
- **`http`** özelliği: `Preferences::from_headers`, `to_header_value`, `PREFER` / `PREFERENCE_APPLIED` sabitleri, `add_vary_prefer` (tekrar çağrılabilir, `Vary: *` değerine saygı gösterir).
- **`tower`** özelliği: `PreferLayer`. Her istekte başlığı bir kez ayrıştırır, `Preferences` ve bir `Applied` tutamacını extensions'a koyar. `Preference-Applied` ve `Vary: Prefer` başlıklarını yalnızca gerçekten bir tercih uygulandıysa yazar. Durum kodunu ve gövdeyi asla değiştirmez.
- **`axum`** özelliği: `Preferences`, `Applied` ve `Option<Applied>` extractor'ları.
- Çekirdek **sıfır bağımlılıklı**, `#![forbid(unsafe_code)]`, Rust 2024, MSRV 1.85.

| Özellik      | Eklenen bağımlılıklar                                      |
|--------------|------------------------------------------------------------|
| (varsayılan) | yok                                                        |
| `http`       | `http`                                                     |
| `tower`      | `http`, `tower-layer`, `tower-service`, `pin-project-lite` |
| `axum`       | yukarıdakiler + `axum-core`                                |

## Kurulum

crates.io'da yayınlanmadı. Git üzerinden kurun:

```sh
cargo add --git https://github.com/yilmazmurad/httpprefer
# Axum desteğiyle:
cargo add --git https://github.com/yilmazmurad/httpprefer --features axum
```

## Kullanım

### Ayrıştırma (bağımlılık yok)

```rust
use std::time::Duration;
use httpprefer::{Handling, Preferences, Return};

let prefs = Preferences::parse(r#"return=minimal, wait=10, handling=strict, foo="a, b""#);
assert_eq!(prefs.return_kind(), Some(Return::Minimal));
assert_eq!(prefs.wait(), Some(Duration::from_secs(10)));
assert_eq!(prefs.handling(), Some(Handling::Strict));
assert_eq!(prefs.get("foo").and_then(|p| p.value()), Some("a, b"));

// Birden çok başlık satırı: bir tercihin ilk geçtiği yer kazanır.
let prefs = Preferences::parse_all(["return=representation", "return=minimal, respond-async"]);
assert_eq!(prefs.return_kind(), Some(Return::Representation));
assert!(prefs.respond_async());
```

### Başlık oluşturma

```rust
use httpprefer::{PreferenceApplied, Preferences, Return, Handling};

// İstemci tarafı: Prefer
let prefer = Preferences::new().with(Return::Minimal).with(Handling::Lenient);
assert_eq!(prefer.to_string(), "return=minimal, handling=lenient");

// Sunucu tarafı: Preference-Applied
let applied = PreferenceApplied::new().with(Return::Minimal).with("respond-async");
assert_eq!(applied.to_string(), "return=minimal, respond-async");
```

### Axum (`axum` özelliği)

```rust
use axum::{Router, http::StatusCode, response::{IntoResponse, Response}, routing::patch};
use httpprefer::{Applied, PreferLayer, Preferences, Return};

async fn update(prefs: Preferences, applied: Applied) -> Response {
    if prefs.respond_async() {
        applied.apply("respond-async");
        return StatusCode::ACCEPTED.into_response();
    }
    if prefs.return_kind() == Some(Return::Minimal) {
        applied.apply(Return::Minimal);
        return StatusCode::NO_CONTENT.into_response();
    }
    r#"{"id":7,"updated":true}"#.into_response()
}

let app: Router = Router::new()
    .route("/items/{id}", patch(update))
    .layer(PreferLayer::new()); // `Vary: Prefer` istemiyorsanız .vary(false)
```

Katman, `Preference-Applied: …` ve `Vary: Prefer` başlıklarını yalnızca handler'ınızın uygulandı diye işaretlediği tercihler için ekler. Çalıştırılabilir bir sunucu örneği [`examples/axum_server.rs`](examples/axum_server.rs) dosyasında:

```sh
cargo run --example axum_server --features axum
curl -i -X PATCH localhost:3000/items/7 -H 'Prefer: return=minimal'
curl -i -X PATCH localhost:3000/items/7 -H 'Prefer: respond-async, wait=0'
curl -i -X PATCH localhost:3000/items/7 -H 'Prefer: handling=strict' -d bogus
```

### Saf Tower / hyper (`tower` özelliği)

Axum kullanmıyorsanız `Preferences` ve `Applied` değerlerini `request.extensions()` içinden okuyun. Ayrıntılar `PreferLayer` belgelerinde.

## Testler

```sh
cargo test --all-features          # birim + entegrasyon (Tower, Axum) + doc testleri
cargo test --no-default-features   # bağımlılıksız çekirdek
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
```

CI şunları çalıştırır: fmt, her özellik kombinasyonu için clippy, stable ve MSRV 1.85 üzerinde testler, uyarıların hata sayıldığı `cargo doc`.

## Lisans

[MIT](LICENSE) © 2026 Murat Yılmaz
