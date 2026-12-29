//! TX1 (docs/design/V0.3.2-PART-B.md §2): the exported board. The file leaves the machine: what it holds, and
//! what a hostile title can do in it.

use hae_team::export::{file_name, html};
use hae_team::views::{
    Board, BoardCard, BoardLane, CameFrom, Lane, LaneChange, SessionRow, Unplanned,
};

const REPO: &str = "repo:git.example.com/acme/tamarind";
/// 2023-11-14 22:13:20 UTC (a fake time near 1 700 000 000: the scan refuses other ten-digit numbers in a team fixture).
const NOW: u64 = 1_700_000_000;
const DAY: u64 = 86_400;

fn card(n: u64, title: &str, lane: Lane) -> BoardCard {
    BoardCard {
        key: format!("card:git.example.com/acme/tamarind#{n}"),
        title: title.into(),
        repository: Some(REPO.into()),
        number: Some(n),
        is_pull: false,
        url: Some(format!("https://git.example.com/acme/tamarind/issues/{n}")),
        state: "open".into(),
        lane,
        status_by: "default".into(),
        since: Some(NOW - 2 * DAY),
        stalled: false,
        pinned_open: false,
        assignees: Vec::new(),
        labels: Vec::new(),
        iteration: None,
        sessions: 0,
        maybe: 0,
        pull_requests: Vec::new(),
        history: Vec::new(),
        came_from: None,
    }
}

fn board(cards: Vec<BoardCard>) -> Board {
    Board {
        repository: Some(REPO.into()),
        cached_age: Some(12 * 60),
        lanes: (Lane::ALL.iter())
            .map(|lane| BoardLane {
                lane: *lane,
                cards: (cards.iter())
                    .filter(|c| c.lane == *lane)
                    .cloned()
                    .collect(),
            })
            .collect(),
        unplanned: Vec::new(),
    }
}

fn page(cards: Vec<BoardCard>) -> String {
    html(&board(cards), "team-knowledge", Some(NOW - 600), NOW)
}

/// What stands between `<` and `>`: a value of a card is only ever in one as a quoted address.
fn tags(page: &str) -> Vec<&str> {
    (page.split('<').skip(1))
        .map(|t| t.split('>').next().unwrap())
        .collect()
}

fn small() -> Board {
    let long = "The upload panel, the command line and the server each have their own idea of how long to wait";
    let mut team_card = card(
        0,
        "Agree on one wording for \u{201c}try again\u{201d}",
        Lane::Next,
    );
    (team_card.number, team_card.url) = (None, None);
    board(vec![
        card(58, long, Lane::Backlog),
        team_card,
        BoardCard {
            stalled: true,
            assignees: vec!["alice".into(), "bob".into()],
            labels: vec!["uploads".into()],
            pull_requests: vec![88],
            ..card(42, "Retry budget for uploads", Lane::Doing)
        },
        BoardCard {
            status_by: "pin:acct:git.example.com/carol".into(),
            is_pull: true,
            since: None,
            ..card(47, "The message is cut off", Lane::Review)
        },
        BoardCard {
            state: "closed".into(),
            ..card(36, "Read Retry-After when it is a date", Lane::Done)
        },
    ])
}

#[test]
fn a_small_board() {
    let page = html(&small(), "team-knowledge", Some(NOW - 600), NOW);
    // The style is the mock's and is long: the rest is what a change should be read in.
    let (head, rest) = page.split_once("<style>").unwrap();
    let (_, body) = rest.split_once("</style>").unwrap();
    insta::assert_snapshot!(format!("{head}{body}"));
}

#[test]
fn an_old_an_unread_and_an_empty_board_say_so() {
    let mut b = board(Vec::new());
    b.cached_age = Some(6 * DAY + 5);
    let old = html(&b, "t", None, NOW);
    assert!(old.contains("This board was 6 days old when it was saved: git.example.com was last read on 8 November 2023"));
    assert!(old.contains("0 cards") && old.matches("No cards").count() == 5);
    assert!(old.contains("were never synced"));
    b.cached_age = None;
    assert!(html(&b, "t", None, NOW).contains("The forge was never read"));
}

#[test]
fn the_export_is_one_file_that_loads_nothing() {
    let page = html(&small(), "team-knowledge", None, NOW);
    let mut links = 0;
    for tag in tags(&page) {
        let name = tag.split_whitespace().next().unwrap_or("");
        assert!(
            ![
                "script", "img", "link", "iframe", "form", "base", "svg", "video", "audio",
                "object", "embed"
            ]
            .contains(&name),
            "{tag}"
        );
        assert!(!tag.contains("src=") && !tag.contains("srcset=") && !tag.contains(" on"));
        if let Some((_, to)) = tag.split_once("href=\"") {
            links += 1;
            assert!(to.starts_with("https://git.example.com/"), "{tag}");
            assert!(tag.contains("rel=\"noopener noreferrer\""), "{tag}");
        }
    }
    assert_eq!(links, 4);
    assert!(!page.contains("url(") && !page.contains("@import"));
}

#[test]
fn the_policy_names_no_base_and_no_form() {
    let page = page(Vec::new());
    assert!(page.contains(
        "<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'\">"
    ));
    assert!(page.contains("<meta name=\"referrer\" content=\"no-referrer\">"));
    // Before the style and before any text of the board.
    assert!(page.find("Content-Security-Policy") < page.find("<title>"));
}

#[test]
fn a_hostile_title_is_text() {
    let bad = "<img src=x onerror=alert(1)></style><script>alert('2')</script> \u{202e}gnp.exe \"&";
    let plain = page(vec![card(1, "x", Lane::Next)]);
    let mut c = card(1, bad, Lane::Next);
    c.assignees = vec![bad.into()];
    c.labels = vec![bad.into()];
    c.state = bad.into();
    c.pull_requests = vec![3];
    let mut b = board(vec![c]);
    b.repository = Some(format!("repo:git.example.com/{bad}"));
    let page = html(&b, bad, None, NOW);
    let names = |p: &str| {
        let mut n: Vec<String> = (tags(p).iter())
            .map(|t| t.split_whitespace().next().unwrap_or("").to_owned())
            .collect();
        n.sort();
        n.dedup();
        n
    };
    // No element the page does not have itself (the chips' `span` and `p` are there).
    assert_eq!(names(&page), names(&plain));
    assert_eq!(page.matches("</style>").count(), 1);
    assert!(!page.contains('\u{202e}') && page.contains("\\u{202e}gnp.exe &quot;&amp;"));
    assert!(page.contains("&lt;script&gt;alert(&#39;2&#39;)"));
}

#[test]
fn a_card_url_on_another_host_is_not_a_link() {
    for url in [
        "https://status.example.org/issues/1",
        "http://git.example.com/acme/tamarind/issues/1",
        "javascript:alert(1)",
        "https://git.example.com.evil.example/1",
        "https://git.example.com:x@evil.example/1",
        "https://evil.example/https://git.example.com/",
        "//git.example.com/1",
    ] {
        let mut c = card(1, "Title", Lane::Next);
        c.url = Some(url.into());
        let page = page(vec![c]);
        assert!(!page.contains("href="), "{url}: {page}");
        assert!(page.contains("<h3>Title</h3><p>"), "{url}");
    }
    // A browser reads `\` as `/`, so this one is on the forge: the link says it as the browser reads it.
    let mut c = card(1, "Title", Lane::Next);
    c.url = Some("https://git.example.com\\@evil.example/1".into());
    assert!(page(vec![c]).contains("href=\"https://git.example.com/@evil.example/1\""));
    // The forge's port is not in a repository's id.
    let mut c = card(1, "Title", Lane::Next);
    c.url = Some("https://GIT.example.com:3000/acme/tamarind/issues/1".into());
    assert!(page(vec![c.clone()]).contains("<a href="));
    // Without a repository there is no host to be on.
    c.repository = None;
    assert!(!page(vec![c]).contains("href="));
}

#[test]
fn no_credential_leaves_in_the_export() {
    let token = "ghp_0123456789abcdefghijABCDEFGHIJ012345";
    let mut linked = card(1, &format!("CI fails with {token}"), Lane::Next);
    linked.labels = vec![token.into()];
    linked.url = Some(format!(
        "https://alice:{token}@git.example.com/acme/tamarind/issues/1?access_token={token}#{token}"
    ));
    let mut shown = linked.clone();
    shown.url = Some(format!("https://alice:{token}@other.example/1?t={token}"));
    let word = card(2, "Token: refresh fails", Lane::Next);
    let page = html(&board(vec![linked, shown, word]), token, None, NOW);
    // The price: a harmless word where a key would stand goes too.
    assert!(page.contains(">Token: *** fails<"), "{page}");
    assert!(!page.contains(token) && !page.contains("ghp_"), "{page}");
    assert!(page.contains("href=\"https://git.example.com/acme/tamarind/issues/1\""));
}

#[test]
fn nothing_of_a_chat_is_in_the_export() {
    let secret = "PRIVATE-CHAT";
    let mut c = card(1, "Title", Lane::Doing);
    c.sessions = 7001;
    c.maybe = 7002;
    c.status_by = format!("inferred:{secret}");
    c.iteration = Some(secret.into());
    c.came_from = Some(CameFrom {
        chat: secret.into(),
        day: secret.into(),
        author: Some(format!("acct:git.example.com/{secret}")),
        note: Some(secret.into()),
        turn: Some(7003),
    });
    let mut b = board(vec![c]);
    b.unplanned = vec![Unplanned {
        repository: format!("repo:git.example.com/{secret}"),
        sessions: vec![SessionRow {
            key: format!("ses:{secret}"),
            title: secret.into(),
            day: secret.into(),
            author: secret.into(),
            branch: Some(secret.into()),
        }],
    }];
    let page = html(&b, "team-knowledge", None, NOW);
    assert!(!page.contains(secret) && !page.contains("700"), "{page}");
}

#[test]
fn who_pinned_or_moved_a_card_is_not_in_the_export() {
    let mut c = card(1, "Title", Lane::Done);
    c.status_by = "pin:acct:git.example.com/mallory".into();
    c.pinned_open = true;
    c.history = vec![LaneChange {
        lane: Lane::Done,
        cause: "pinned by acct:git.example.com/mallory".into(),
        at: NOW,
    }];
    c.assignees = vec!["alice".into()];
    let page = page(vec![c]);
    assert!(!page.contains("mallory") && !page.contains("pinned by"));
    assert!(page.contains("<span>pinned</span>") && page.contains("<p>alice · "));
}

#[test]
fn the_file_name_is_one_plain_word() {
    assert_eq!(
        file_name("Billing", NOW),
        "hae-board-Billing-2023-11-14.html"
    );
    assert_eq!(
        file_name("../../etc/x y", NOW),
        "hae-board-etc-x-y-2023-11-14.html"
    );
    for name in ["", "..", "/", "\u{202e}"] {
        assert_eq!(file_name(name, NOW), "hae-board-team-2023-11-14.html");
    }
    assert!(file_name(&"é".repeat(500), NOW).len() < 255);
}
