import { describe, expect, it } from "vitest";
import * as worker from "../src/index.ts";

describe("the Worker module", () => {
  it("exports only its default handler: workerd refuses any other export", () => {
    expect(Object.keys(worker)).toEqual(["default"]);
  });
});
