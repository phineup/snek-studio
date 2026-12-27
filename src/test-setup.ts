// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.

import { cleanup } from "@testing-library/react";
import { afterEach } from "vitest";

// What jsdom lacks and UI SDK needs (see "Testing" in @ui-sdk/core docs).
HTMLElement.prototype.showPopover = function () {};
HTMLElement.prototype.hidePopover = function () {};
Element.prototype.getAnimations = () => [];
Element.prototype.scrollIntoView = function () {};
Element.prototype.checkVisibility = () => true;
Element.prototype.getClientRects = () => [] as unknown as DOMRectList;
// Charts draw nothing in a container without a size.
Element.prototype.getBoundingClientRect = () => new DOMRect(0, 0, 640, 320);
document.elementFromPoint = () => null;
document.elementsFromPoint = () => [];
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
window.matchMedia ??= (query: string) =>
  ({ matches: false, media: query, addEventListener() {}, removeEventListener() {} }) as unknown as MediaQueryList;
document.head.append(Object.assign(document.createElement("style"), { textContent: "[popover] { display: block !important }" }));

afterEach(cleanup);
