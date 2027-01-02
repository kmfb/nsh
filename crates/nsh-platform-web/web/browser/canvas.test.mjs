// The browser host's canvas facade without a browser or nsh.wasm:
// `node --test crates/nsh-platform-web/web/browser/canvas.test.mjs`.
import test from "node:test";
import assert from "node:assert/strict";
import { createCanvas } from "./canvas.js";

function browserContext() {
  const invoke = (op, args) => {
    if (op === 600) return { path: [], context: [], properties: [] };
    if (op === 603) return args[2].length;
  };
  const { OffscreenCanvas } = createCanvas(invoke, {}, {}, () => true, () => {});
  return new OffscreenCanvas(10, 10).getContext("2d");
}

test("an odd line dash comes back repeated", () => {
  const context = browserContext();
  context.setLineDash([5]);
  assert.deepEqual(context.getLineDash(), [5, 5]);
  context.setLineDash([1, 2, 3]);
  assert.deepEqual(context.getLineDash(), [1, 2, 3, 1, 2, 3]);
});

test("an even line dash comes back as it was set", () => {
  const context = browserContext();
  context.setLineDash([1, 2]);
  assert.deepEqual(context.getLineDash(), [1, 2]);
});

test("a context without a dash gives an empty list", () => {
  assert.deepEqual(browserContext().getLineDash(), []);
});

test("changing the returned dash does not change the context", () => {
  const context = browserContext();
  context.setLineDash([1, 2]);
  context.getLineDash().push(9);
  assert.deepEqual(context.getLineDash(), [1, 2]);
});

test("a number is measured as the text it is drawn as", () => {
  assert.equal(browserContext().measureText(42).width, 2);
});

test("a string is measured as it is", () => {
  assert.equal(browserContext().measureText("hello").width, 5);
});

test("measureText gives the font's line box as well as the width", () => {
  const calls = [];
  const invoke = (op, args) => {
    calls.push(op);
    if (op === 600) return { path: [], context: [], properties: [{ name: "font", initial: "10px sans-serif" }, { name: "fontVariantNumeric", initial: "normal" }] };
    if (op === 603) return 120;
    if (op === 606) { assert.equal(args[0], "64px serif"); return [59.5, 15.4]; }
    throw new Error(`op ${op}`);
  };
  const { OffscreenCanvas } = createCanvas(invoke, {}, {}, () => true, () => {});
  const g = new OffscreenCanvas(1, 1).getContext("2d");
  g.font = "64px serif";
  const m = g.measureText("Sample text");
  assert.equal(m.width, 120);
  assert.equal(calls.includes(606), false, "measured only when read");
  assert.equal(m.fontBoundingBoxAscent, 59.5);
  assert.equal(m.fontBoundingBoxDescent, 15.4);
});

function offscreenRecording() {
  const drawings = [];
  const invoke = (op, args) => {
    if (op === 600) {
      return {
        path: [],
        context: [
          { name: "fillRect", code: 21, defaults: [0, 0, 0, 0] },
          { name: "clearRect", code: 23, defaults: [0, 0, 0, 0] },
        ],
        properties: [
          { name: "lineWidth", code: 26, initial: 1 },
          { name: "globalAlpha", code: 32, initial: 1 },
          { name: "globalCompositeOperation", code: 33, initial: "source-over" },
        ],
      };
    }
    if (op === 605) return args[0].map(() => true);
    throw new Error(`op ${op}`);
  };
  const request = (op, out) => {
    if (op === 604) {
      drawings.push([...out]);
      return Promise.resolve();
    }
    throw new Error(`request ${op}`);
  };
  const { OffscreenCanvas } = createCanvas(invoke, {}, {}, () => true, () => {}, request);
  const canvas = new OffscreenCanvas(100, 100);
  return { canvas, cx: canvas.getContext("2d"), drawings };
}

test("offscreen clearRect does not keep properties restored after save", () => {
  const { canvas, cx, drawings } = offscreenRecording();
  cx.fillStyle = "blue";
  cx.lineWidth = 2;
  cx.setLineDash([4, 2]);
  cx.save();
  cx.fillStyle = "red";
  cx.lineWidth = 40;
  cx.setLineDash([1]);
  cx.globalAlpha = 0.25;
  cx.globalCompositeOperation = "destination-out";
  cx.fillRect(0, 0, 100, 100);
  cx.restore();
  cx.clearRect(0, 0, 100, 100);
  cx.save();
  cx.strokeStyle = { __av: 0 };
  cx.restore();
  cx.clearRect(0, 0, 100, 100);
  cx.fillRect(0, 0, 10, 10);
  canvas.convertToBlob();
  assert.equal(drawings.length, 1);
  assert.deepEqual(drawings[0], [24, "blue", 26, 2, 30, [4, 2], 21, 0, 0, 10, 10]);
});

test("offscreen clearRect unwinds nested saves and properties first set inside a save", () => {
  const { canvas, cx, drawings } = offscreenRecording();
  cx.fillStyle = "blue";
  cx.save();
  cx.fillStyle = "green";
  cx.globalAlpha = 0.5;
  cx.save();
  cx.fillStyle = "red";
  cx.fillStyle = "yellow";
  cx.globalAlpha = 0.2;
  cx.lineWidth = 8;
  cx.restore();
  cx.clearRect(0, 0, 100, 100);
  cx.lineWidth = 4;
  cx.restore();
  cx.restore();
  cx.clearRect(0, 0, 100, 100);
  cx.fillRect(0, 0, 10, 10);
  canvas.convertToBlob();
  cx.save();
  cx.fillStyle = "red";
  cx.restore();
  cx.clearRect(0, 0, 100, 100);
  cx.fillRect(0, 0, 10, 10);
  canvas.convertToBlob();
  assert.equal(drawings.length, 2);
  for (const ops of drawings) {
    assert.deepEqual(ops, [24, "blue", 21, 0, 0, 10, 10]);
  }
});
