// T107-006, T107-017: what `hide_credentials` hides and what it leaves, one list for every place it guards.
// Included by the tests of hae-protocol, hae-knowledge, hae-team and hae-core.

/// All made up, each in a shape a real one has. Hidden whole.
const SECRETS: &[&str] = &[
    // a cloud key: 40 characters of base64, two slashes; also in front, with a `+`, short parts
    "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
    "/Jalr1Utn7EMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
    "q9Zt+Lw2/Hc7VbNx4RmKe8Yp+Ud3/SaJf6GtQo1i",
    "aB3x/K9fQ/zT7w/Lm2P/vR8s/Yd4N/cH6j/We1Gk",
    // a long blob
    "Vm0wd2QyUXlWa1pPVldoVFYwZDRWVll3Wkc5V1ZsbDNXa2M1VjFac2JETlhhMk0xVmpGYWMySkVUbGhoTVVwVVZtcEdZV015/a+==",
    "TG9yZW0gaXBzdW0/ZG9sb3Igc2l0IGFtZXQ/Y29uc2VjdGV0dXI9",
    // a web token, and one part of it
    "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U",
    "dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U",
    // short parts with dots, dashes and slashes, and words that name no file
    "aB3x.K9fQ-zT7w/Lm2P.vR8s-Yd4N/cH6j.We1G",
    "Correct7/Horse-Battery/Staple.Orchard/Lantern",
    // one inside a path, or behind what looks like one
    "a-b/wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
    "/Users/jane/wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
    "keys/wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY.txt",
    "hooks.example.com/services/T00000000/B00000000/Ab1Cd2Ef3Gh4Ij5Kl6Mn7Op8",
    "/Users/jane/Ab1Cd2Ef3Gh4Ij5Kl6Mn7Op8Qr9St0Uv",
    "~/keys/Ab1Cd2Ef3Gh4Ij5Kl6Mn7Op8Qr9St0Uv",
    concat!("/home/ana/gh", "p_Ab1Cd2Ef3Gh4Ij5Kl6Mn7Op8Qr9St0Uv"),
];

/// `(URL, the part of it that is hidden)`.
const URLS: &[(&str, &str)] = &[
    (
        "postgres://ana:fA/k3+pW@db.example.com:5432/orders",
        "fA/k3+pW",
    ),
    ("amqp://ana:48213/ab+cd@mq.example.com/v", "48213/ab+cd"),
    ("redis://:fA/k3/@cache", "fA/k3/"),
    ("mysql://ana:f@A/k3@db/x", "f@A/k3"),
    (
        "smtp://ana@example.com:fA?k3/pW@mail.example.com",
        "fA?k3/pW",
    ),
    (
        "https://Ab1Cd2Ef3Gh4Ij5Kl6Mn7Op8Qr9St0Uv@git.example.com/a/b",
        "Ab1Cd2Ef3Gh4Ij5Kl6Mn7Op8Qr9St0Uv",
    ),
];

/// `(link, the secret in its path)` (T107-017).
const PATH_LINKS: &[(&str, &str)] = &[
    // a chat's webhooks
    (
        "https://hooks.example.com/services/T0ABC1DEF/B0GHI2JKL/x7Kq2mPz9Lw4Rt6Yv1Ns8Bd3",
        "x7Kq2mPz9Lw4Rt6Yv1Ns8Bd3",
    ),
    (
        "https://hooks.example.com/services/T0ABC1DEF/B0GHI2JKL/xKqmPzLwRtYvNsBdHgFjCaUe",
        "xKqmPzLwRtYvNsBdHgFjCaUe",
    ),
    (
        "https://chat.example.com/api/webhooks/112233445566778899/q9Zt-Lw2_Hc7VbNx4RmKe8Yp-Ud3_SaJf6GtQo1iWk5Xr",
        "q9Zt-Lw2_Hc7VbNx4RmKe8Yp-Ud3_SaJf6GtQo1iWk5Xr",
    ),
    (
        "https://api.example.org/bot123456789:Zt9Lw2Hc7VbNx4RmKe8YpUd3SaJf6GtQo1i/sendMessage",
        "bot123456789:Zt9Lw2Hc7VbNx4RmKe8YpUd3SaJf6GtQo1i",
    ),
    // hex, a UUID, base64 with its `/` and `+` escaped, a document's id
    (
        "https://ci.example.com/hook/9f2a0b1c2d3e4f5061728394/run",
        "9f2a0b1c2d3e4f5061728394",
    ),
    (
        "https://share.example.com/f/550e8400-e29b-41d4-a716-446655440000/view",
        "550e8400-e29b-41d4-a716-446655440000",
    ),
    (
        "https://files.example.com/s/q9Zt%2BLw2%2FHc7VbNx4RmKe8Yp%3D/report.pdf",
        "q9Zt%2BLw2%2FHc7VbNx4RmKe8Yp%3D",
    ),
    (
        "https://docs.example.com/document/d/1aB3xK9fQzT7wLm2PvR8sYd4NcH6jWe1GkUo5Xi0/edit",
        "1aB3xK9fQzT7wLm2PvR8sYd4NcH6jWe1GkUo5Xi0",
    ),
    // 40 hex that name no commit
    (
        "https://paste.example.com/raw/3f9a0c21d4e5b6a7c8d9e0f1a2b3c4d5e6f7a8b9",
        "3f9a0c21d4e5b6a7c8d9e0f1a2b3c4d5e6f7a8b9",
    ),
];

/// `(link, the secret in its query or fragment)` (T107-017).
const QUERY_LINKS: &[(&str, &str)] = &[
    (
        "https://app.example.com/join?token=ab12cd&lang=en",
        "ab12cd",
    ),
    ("https://maps.example.com/tile?z=3&KEY=k1-short", "k1-short"),
    (
        "https://app.example.com/cb#access_token=zz9plural&state=on",
        "zz9plural",
    ),
    ("https://app.example.com/v1/list?api_key=k9&page=2", "k9"),
    // a storage link signed in advance: its signature, base64 and hex; under a plain name
    (
        "https://store.example.net/box/report.pdf?sv=2026-12-01&sp=r&sig=q9Zt%2BLw2%2FHc7V%3D",
        "q9Zt%2BLw2%2FHc7V%3D",
    ),
    (
        "https://s3.example.com/b/report.pdf?X-Amz-Expires=900&X-Amz-Signature=0a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f9",
        "0a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f9",
    ),
    (
        "https://store.example.net/get?v=aB3x/K9fQ/zT7w/Lm2P/vR8s/Yd4N&n=1",
        "aB3x/K9fQ/zT7w/Lm2P/vR8s/Yd4N",
    ),
];

/// Links with no secret: every word of them stays (T107-017).
const PLAIN_LINKS: &[&str] = &[
    "https://blog.example.com/2026/12/how-to-build-a-2-tier-app-with-rust-and-sqlite-in-2026",
    "https://en.example.org/wiki/List_of_countries_by_GDP_(nominal)_per_capita",
    "https://ja.example.org/wiki/%E3%83%97%E3%83%AD%E3%82%B0%E3%83%A9%E3%83%9F%E3%83%B3%E3%82%B0",
    "https://blog.example.com/@ana/why-the-export-times-out-on-large-invoices-3f2a9c81bd7e",
    "https://docs.example.com/api/InvoiceWriterServiceFactoryBuilder/index.html",
    "https://dl.example.com/releases/v0.3.1/haecceity-0.3.1-aarch64-apple-darwin.tar.gz",
    "https://git.example.com/acme/billing/commit/3f9a0c21d4e5b6a7c8d9e0f1a2b3c4d5e6f7a8b9",
    "https://git.example.com/acme/billing/src/commit/3f9a0c21d4e5b6a7c8d9e0f1a2b3c4d5e6f7a8b9/src/lib.rs",
    "https://git.example.com/acme/billing/pulls/13/commits/3f9a0c21d4e5b6a7c8d9e0f1a2b3c4d5e6f7a8b9",
];

/// Paths with capitals and digits, long enough for the rule of a token. Shown.
const PATHS: &[&str] = &[
    "/Users/jane/.local/state/hae/gitea-test/tmp3/orders2/README.md",
    "/Users/jane/orca/workspaces/NeMoSentinel/fix-T107",
    "/private/var/folders/x5/8bh4zq0d4x1_n0000gn/T/hae-claude-cwd-501",
    "/Users/jane/Documents/Projects2024/ShopFront/src",
    "/home/ana/work/Billing2/src/main/InvoiceWriter.java",
    "/Users/jane/orca/workspaces/NeMoSentinel/fix-T91r/docs",
    "crates/hae-knowledge/src/T107Reader.rs",
    "docs/design/notes/KNOWLEDGE-CORE-2.md",
    "./target/debug/build/Billing2/out/listing",
    "../ShopFront2/services/orders/src/handlers",
    "~/Documents/Projects2024/ShopFront/src",
];
