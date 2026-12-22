// 0.3.1 B0: the nine typed calls send their method and params and return the result as the host sent it.
import { describe, expect, it } from "vitest";
import {
  catalogAdd,
  catalogGet,
  catalogRemove,
  catalogSearch,
  type Requester,
  setupKeyRemove,
  setupKeySet,
  setupLocal,
  setupModels,
  setupStatus,
} from "../src/wire/client";

function recorder(): { sent: [string, unknown][]; client: Requester } {
  const sent: [string, unknown][] = [];
  const client: Requester = {
    request: <T>(method: string, params?: unknown) => {
      sent.push([method, params]);
      return Promise.resolve({ method } as T);
    },
  };
  return { sent, client };
}

describe("0.3.1 wire calls", () => {
  it("each call names its method and passes its params", async () => {
    const { sent, client } = recorder();
    const vars = { Authorization: "MCP_ACME_TOKEN" };
    const answers = await Promise.all([
      catalogSearch(client, { query: "issues" }),
      catalogGet(client, { name: "io.github.acme/issues", version: "1.0.0" }),
      catalogAdd(client, { name: "n", version: "1", remote: 0, recipe_hash: "h", local_name: "acme", vars }),
      catalogRemove(client, { local_name: "acme" }),
      setupStatus(client),
      setupLocal(client),
      setupModels(client, { provider: "nvidia" }),
      setupKeySet(client, { provider: "nvidia", key: "not-a-real-key", check: true }),
      setupKeyRemove(client, { provider: "nvidia" }),
    ]);
    expect(sent.map(([m]) => m)).toEqual([
      "catalog/search",
      "catalog/get",
      "catalog/add",
      "catalog/remove",
      "setup/status",
      "setup/local",
      "setup/models",
      "setup/key_set",
      "setup/key_remove",
    ]);
    expect(sent[2]![1]).toMatchObject({ local_name: "acme", vars });
    expect(sent[4]![1]).toEqual({});
    expect(answers.map((a) => (a as unknown as { method: string }).method)).toEqual(sent.map(([m]) => m));
  });
});
