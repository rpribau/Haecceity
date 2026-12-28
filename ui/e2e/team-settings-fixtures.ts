// Settings › Team and forges (ST6d) on the pretend host of settings-host.ts: the team rows, a Gitea of your own
// (git.home.lan, signed in or not) and the rows a new host (git.lab.lan) gets once it is added. The confirmations' words
// are the real host's (crates/hae-host/src/settings.rs and the table's sentences, crates/hae-config/src/settings.rs).
import type { HostRowFixture, SettingsHostFixture } from "./settings-host";
import type { MockWireOptions } from "./mock-wire";
import { hostFixture, settingsOptions } from "./settings-fixtures";

const list = { kind: "list", max: 64, item_max: 256 } as const;
const REDACT = ["*.pem", "*.key", ".env*", "id_rsa*", "*.p12", "credentials*"];
const ORDER = (values: string[]) => (o: unknown, n: unknown) => (values.indexOf(String(n)) > values.indexOf(String(o)) ? "confirmed" : "direct");
const fewer = (o: unknown, n: unknown) => ((Array.isArray(n) ? n.length : 0) < (Array.isArray(o) ? o.length : 0) ? "confirmed" : "direct");

/** The first lines of the test root (crates/hae-tools/tests/fixtures/tls-root.pem): the page only counts its certificates. */
export const ROOT_PEM = `-----BEGIN CERTIFICATE-----
MIIBfjCCASSgAwIBAgIUJL/12lXEyXer6Q0htWQtBisr3JYwCgYIKoZIzj0EAwIw
HTEbMBkGA1UEAwwSc2VudGluZWwgdGVzdCByb290MB4XDTI2MTIxMzA0MTIxMloX
-----END CERTIFICATE-----
`;

const forgeRow = (host: string, field: string, r: Omit<HostRowFixture, "key">): HostRowFixture => ({
  key: `forge."${host}".${field}`,
  path: ["forge", host, field],
  pattern: `forge.*.${field}`,
  label: { kind: "Kind", allow_private: "It is on my own network", ca_file: "Its certificate", client_id: "Its sign-in app" }[field],
  ...r,
});

/** A forge's rows; `signedIn`: served `never` with "Sign out of … first" ([A11]). */
function forge(host: string, mine: { kind?: string; allow_private?: boolean; ca_file?: string } | null, signedIn = false): HostRowFixture[] {
  const never = signedIn ? { class: "never" as const, why: `Sign out of ${host} first.` } : {};
  // The real host's lines (crates/hae-host/src/settings.rs `view` and ST6d's certificate lines).
  const lines = [
    { label: "Kind", after: "gitea", mono: false },
    { label: "It is on my own network", after: "On", mono: false },
    { label: "Its certificate", after: `~/.config/hae/forge-ca/${host}-4f2a91c07b3e5d18.pem`, mono: true },
    { label: "Certificates in the file", after: "1 certificate", mono: false },
    { label: "The certificate's fingerprint (SHA-256)", after: FINGERPRINT, mono: true },
  ];
  const add = (title: string) => () => ({
    title,
    lines,
    means: [`When you sign in, ${host} receives your sign-in and Haecceity sends it your team's work.`, "Haecceity will connect to it even though it is not on the public internet.", "Compare the fingerprint with the one your administrator gave you. If they differ, do not confirm."],
    weakening: true,
  });
  const title = mine ? `Change these settings of ${host}?` : `Add your own Gitea at ${host}?`;
  return [
    forgeRow(host, "kind", { kind: { kind: "choice", values: ["github", "gitlab", "gitea", "azure_devops"] }, value: mine?.kind ?? null, default: null, ...(mine?.kind ? { mine: mine.kind } : {}), class: "confirmed", view: add(title), ...never }),
    forgeRow(host, "allow_private", {
      kind: { kind: "bool" },
      value: mine?.allow_private ?? false,
      default: false,
      ...(mine?.allow_private !== undefined ? { mine: mine.allow_private } : {}),
      class: "confirmed",
      classOf: (_o, n) => (n === true ? "confirmed" : "direct"),
      view: () => ({ title: "Change “It is on my own network”?", means: ["Haecceity then connects to this address even though it is not on the public internet."], weakening: true }),
      ...never,
    }),
    forgeRow(host, "ca_file", {
      kind: { kind: "path" },
      value: mine?.ca_file ?? null,
      default: null,
      ...(mine?.ca_file ? { mine: mine.ca_file } : {}),
      class: "confirmed",
      classOf: (_o, n) => (n === null ? "direct" : "confirmed"),
      view: () => ({ title: "Change “Its certificate”?", means: ["Haecceity then trusts the certificates this authority signs, for this host.", "Compare the fingerprint with the one your administrator gave you. If they differ, do not confirm."], weakening: true, mono: true }),
      ...never,
    }),
    forgeRow(host, "client_id", {
      kind: { kind: "text", max: 256 },
      value: mine ? "haecceity-app" : null,
      default: null,
      ...(mine ? { mine: "haecceity-app" } : {}),
      class: "confirmed",
      view: () => ({ title: "Change “Its sign-in app”?", means: ["The sign-in to this host registers as this app."], mono: true }),
      ...never,
    }),
  ];
}

export const teamRows: HostRowFixture[] = [
  { key: "team.repository", kind: { kind: "text", max: 512 }, value: "https://git.home.lan/tamarind/team.git", default: null, mine: "https://git.home.lan/tamarind/team.git", origin: "user", class: "never", why: "Your team is started and joined in the Team place." },
  { key: "team.level", kind: { kind: "choice", values: ["work", "notes"] }, value: "work", default: "work", class: "confirmed", classOf: ORDER(["work", "notes"]), view: () => ({ title: "Change “What is published”?", means: ["The texts of your notes are then published to the team too."] }) },
  { key: "team.chats.share", kind: { kind: "choice", values: ["off", "notes", "excerpts"] }, value: "off", default: "off", class: "confirmed", classOf: ORDER(["off", "notes", "excerpts"]), view: () => ({ title: "Change “Sharing from a chat”?", means: ["More of a chat may then be shared with the team."] }) },
  { key: "team.redact", kind: list, value: REDACT, default: REDACT, class: "confirmed", classOf: fewer, view: () => ({ title: "Change “Never published: files”?", means: ["These files can then be named in what is published."] }) },
  { key: "team.redact_labels", kind: list, value: [], default: [], class: "confirmed", classOf: fewer, view: () => ({ title: "Change “Never published: words”?", means: ["These words can then appear in what is published."] }) },
  { key: "team.sync_minutes", kind: { kind: "int", min: 1, max: 1440, unit: "minutes" }, value: 10, default: 10, page: false, why: "Not in this page yet." },
];

const FINGERPRINT = "4F:2A:91:C0:7B:3E:5D:18:A2:66:0F:E4:93:1B:7C:D5:28:4A:B9:03:6E:F1:52:8D:C7:10:3A:9E:64:B2:0D:9C";
const COPY = "/Users/me/.config/hae/forge-ca/git.home.lan-4f2a91c07b3e5d18.pem";

/** The pretend host with the team rows and the forges: `signedIn` puts a sign-in on git.home.lan. */
export function teamHost(signedIn = false): SettingsHostFixture {
  return {
    ...hostFixture,
    signIns: [
      { what: "forge", id: "git.home.lan", held: signedIn ? "signed_in" : "none" },
      { what: "forge", id: "github.com", held: "none" },
    ],
    rows: [...hostFixture.rows, ...teamRows, ...forge("git.home.lan", { kind: "gitea", allow_private: true, ca_file: COPY }, signedIn), ...forge("git.lab.lan", null)],
  };
}

export const teamOptions = (signedIn = false): MockWireOptions => ({ ...settingsOptions, settingsHost: teamHost(signedIn) });
