import { describe, expect, it } from "vitest";
import { homeOf, placeFromEvent } from "./place";

describe("places a notification can open", () => {
  it("opens the activity list for an error or a finished job", () => {
    expect(placeFromEvent("activity")).toEqual({ section: "settings", tab: "activity" });
  });

  it("opens the replies for the first hour of a post, and Scout for a finished session", () => {
    expect(placeFromEvent("inbox")).toEqual(homeOf("inbox"));
    expect(placeFromEvent("scout")).toEqual(homeOf("scout"));
  });

  it("opens the queue for a post that is ready", () => {
    expect(placeFromEvent("queue")).toEqual({ section: "write", tab: "queue" });
  });

  it("opens the start page for a name that it does not know", () => {
    expect(placeFromEvent("creator")).toEqual({ section: "today" });
    expect(placeFromEvent("toString")).toEqual({ section: "today" });
  });
});
