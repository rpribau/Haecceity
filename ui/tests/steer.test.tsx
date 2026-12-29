import { afterEach, describe, expect, it } from "vitest";
import { app } from "../src/state/app";
import { openPage, png, type Opened } from "./composer-helpers";

let page: Opened;
afterEach(() => page?.close());

const hints = () => page.box.querySelector(".key-hints")!.textContent;
const running = async (attach: object = {}) => {
  page = await openPage({ attach: { hold: true, ...attach } });
  await page.type("Fix the message");
  await page.key({ key: "Enter" });
};

describe("steer", () => {
  it("enter_queues_and_ctrl_enter_steers", async () => {
    await running();
    await page.type("then the tests");
    await page.key({ key: "Enter" });
    expect(page.ops().at(-1)).toEqual({ type: "user_input", text: "then the tests" });
    expect(page.box.querySelector(".next")!.textContent).toBe("Next:then the tests");
    await page.type("stop, only the message");
    await page.key({ key: "Enter", ctrlKey: true });
    expect(page.ops().at(-1)).toEqual({ type: "steer", text: "stop, only the message" });
    await page.type("and at 390");
    await page.key({ key: "Enter", metaKey: true });
    expect(page.ops().at(-1)).toEqual({ type: "steer", text: "and at 390" });
    await page.type("/steer leave the buttons");
    await page.key({ key: "Enter" });
    expect(page.ops().at(-1)).toEqual({ type: "steer", text: "leave the buttons" });
    expect(page.editor().value).toBe("");
  });

  it("the_steer_button_shows_only_while_a_turn_runs_and_there_is_something_to_send", async () => {
    page = await openPage({ attach: { hold: true } });
    expect(page.acts()).toEqual(["Send"]);
    await page.type("Fix it");
    expect(page.acts()).toEqual(["Send"]);
    await page.key({ key: "Enter" });
    expect(page.acts()).toEqual(["Stop"]);
    expect(hints()).toBe("Esc stop↵ queues what you type");
    await page.type("also this");
    expect(page.acts()).toEqual(["Queue", "Steer", "Stop"]);
    expect(hints()).toBe("↵ queueCtrl+↵ steerEsc stop");
    await page.type("");
    await page.paste([new File([png(10, 10)], "a.png", { type: "image/png" })]);
    expect(page.acts()).toEqual(["Queue", "Steer", "Stop"]);
    await page.click(".att-do:not(.att-enter)");
    expect(page.ops().at(-1)).toEqual({ type: "steer", text: "", attachments: [{ from: "upload", id: "up_1" }] });
    expect(page.acts()).toEqual(["Stop"]);
  });

  it("with no turn it is a message, and a refused one comes back with what was attached", async () => {
    page = await openPage({ attach: { hold: true, refuseSteer: "too many steers in one minute" } });
    await page.type("/steer");
    await page.key({ key: "Enter" });
    expect([page.ops().some((o) => o.type === "steer"), app.getState().toasts.at(-1)?.text]).toEqual([false, "Write what to do now after /steer."]);
    await page.type("/steer begin");
    await page.key({ key: "Enter" });
    expect(page.ops().at(-1)).toEqual({ type: "user_input", text: "begin" });
    await page.paste([new File([png(10, 10)], "a.png", { type: "image/png" })]);
    await page.type("no, this");
    await page.key({ key: "Enter", ctrlKey: true });
    expect([page.editor().value, page.chips()]).toEqual(["no, this", ["a.png 10 × 10"]]);
  });

  it("a host that cannot steer keeps the 0.3.1 row", async () => {
    page = await openPage({ attach: undefined, script: [{ type: "turn_started" }] });
    await page.wait(60);
    await page.type("later");
    expect(page.acts()).toEqual(["Stop"]);
    expect(hints()).toContain("↵ send");
    await page.key({ key: "Enter", ctrlKey: true });
    expect(page.ops().at(-1)?.type).toBe("user_input");
  });
});
