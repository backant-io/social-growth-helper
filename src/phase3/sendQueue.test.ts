import { describe, expect, it } from "vitest";
import { enqueueSend } from "./sendQueue";

describe("enqueueSend", () => {
  it("runs reply sends one after the other", async () => {
    const order: number[] = [];
    let release!: () => void;
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    const first = enqueueSend(async () => {
      order.push(1);
      await gate;
      order.push(2);
    });
    const second = enqueueSend(async () => {
      order.push(3);
    });
    while (order.length === 0) await Promise.resolve();
    expect(order).toEqual([1]);
    release();
    await Promise.all([first, second]);
    expect(order).toEqual([1, 2, 3]);
  });
});
