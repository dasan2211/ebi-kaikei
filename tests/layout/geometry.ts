import type { Page } from "@playwright/test";

export type LayoutIssue = {
  kind: string;
  element: string;
  text: string;
  detail: string;
};

/** Check rendered geometry, rather than CSS declarations or screenshot baselines. */
export async function inspectLayout(page: Page): Promise<LayoutIssue[]> {
  return page.evaluate(() => {
    const tolerance = 2;
    const issues: LayoutIssue[] = [];
    const dialogs = [...document.querySelectorAll<HTMLElement>('[role="dialog"], [role="alertdialog"]')];
    const roots = dialogs.length ? dialogs : [...document.querySelectorAll<HTMLElement>(".app-shell, .setup-page, .app-backup-status, .test-profile-banner, [data-layout-test]")];
    const visible = (element: Element) => {
      const style = getComputedStyle(element);
      const rect = element.getBoundingClientRect();
      return rect.width > 0 && rect.height > 0 && style.visibility !== "hidden" && style.display !== "none";
    };
    const identify = (element: Element) => `${element.tagName.toLowerCase()}${element.id ? `#${element.id}` : ""}${[...element.classList].map(name => `.${name}`).join("")}`;
    const add = (kind: string, element: Element, detail: string) => issues.push({
      kind, element: identify(element), text: (element.getAttribute("aria-label") || element.textContent || "").trim().replace(/\s+/g, " ").slice(0, 140), detail
    });
    const textNodes = (element: Element) => {
      const walker = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
      const nodes: Text[] = [];
      let node: Node | null;
      while ((node = walker.nextNode())) {
        const parent = node.parentElement;
        if (!parent || !node.textContent?.trim() || !visible(parent)) continue;
        if (parent.closest('.sr-only, [aria-hidden="true"], [role="tooltip"], script, style, select, textarea')) continue;
        nodes.push(node as Text);
      }
      return nodes;
    };
    const rectsFor = (node: Text, start = 0, end = node.length) => {
      const range = document.createRange();
      range.setStart(node, start);
      range.setEnd(node, end);
      return [...range.getClientRects()].filter(rect => rect.width > 0 && rect.height > 0);
    };
    const scrollAncestor = (element: Element, stop: Element) => {
      let parent = element.parentElement;
      while (parent && parent !== stop) {
        if (/(auto|scroll)/.test(getComputedStyle(parent).overflowX) && parent.scrollWidth > parent.clientWidth + tolerance) return true;
        parent = parent.parentElement;
      }
      return false;
    };
    const clipAxes = (element: Element) => {
      const style = getComputedStyle(element);
      return {
        x: /hidden|clip|auto|scroll/.test(style.overflowX),
        y: /hidden|clip|auto|scroll/.test(style.overflowY)
      };
    };
    const paddingBox = (element: Element) => {
      const box = element.getBoundingClientRect();
      const left = box.left + element.clientLeft;
      const top = box.top + element.clientTop;
      return { left, top, right: left + element.clientWidth, bottom: top + element.clientHeight };
    };
    const visibleBox = (element: Element, root: Element) => {
      const box = element.getBoundingClientRect();
      let bounds = { left: box.left, right: box.right, top: box.top, bottom: box.bottom };
      for (let parent = element.parentElement; parent && parent !== root; parent = parent.parentElement) {
        const axes = clipAxes(parent);
        const clip = paddingBox(parent);
        bounds = {
          left: axes.x ? Math.max(bounds.left, clip.left) : bounds.left,
          right: axes.x ? Math.min(bounds.right, clip.right) : bounds.right,
          top: axes.y ? Math.max(bounds.top, clip.top) : bounds.top,
          bottom: axes.y ? Math.min(bounds.bottom, clip.bottom) : bounds.bottom
        };
      }
      return bounds;
    };
    const groupSelector = ".template-card, .feature-card, .settings-card, .table-card, .entry-card, .setup-card, .topbar, .sidebar, .page-heading, [role=dialog], [role=alertdialog], [data-layout-test]";

    for (const root of roots) {
      for (const button of root.querySelectorAll<HTMLButtonElement>("button")) {
        if (!visible(button)) continue;
        const box = button.getBoundingClientRect();
        const style = getComputedStyle(button);
        if (box.width < 24 - tolerance || box.height < 24 - tolerance) add("collapsed-button", button, `${box.width.toFixed(1)} × ${box.height.toFixed(1)}px`);
        const inner = {
          left: box.left + parseFloat(style.paddingLeft) + parseFloat(style.borderLeftWidth),
          right: box.right - parseFloat(style.paddingRight) - parseFloat(style.borderRightWidth),
          top: box.top + parseFloat(style.paddingTop) + parseFloat(style.borderTopWidth),
          bottom: box.bottom - parseFloat(style.paddingBottom) - parseFloat(style.borderBottomWidth)
        };
        const nodes = textNodes(button);
        const fragments = nodes.flatMap(node => rectsFor(node));
        if (fragments.some(rect => rect.left < inner.left - tolerance || rect.right > inner.right + tolerance || rect.top < inner.top - tolerance || rect.bottom > inner.bottom + tolerance)) {
          add("button-text-overflow", button, "Label extends outside the button's available content area");
        }
        let clippedBy: Element | undefined;
        for (const node of nodes) {
          for (let parent = node.parentElement; parent && parent !== button; parent = parent.parentElement) {
            const axes = clipAxes(parent);
            const clip = paddingBox(parent);
            if (rectsFor(node).some(rect => (
              (axes.x && (rect.left < clip.left - tolerance || rect.right > clip.right + tolerance))
              || (axes.y && (rect.top < clip.top - tolerance || rect.bottom > clip.bottom + tolerance))
            ))) {
              clippedBy = parent;
              break;
            }
          }
          if (clippedBy) break;
        }
        if (clippedBy) add("clipped-button-text", button, `Label is clipped by ${identify(clippedBy)}`);
      }

      for (const choice of root.querySelectorAll<HTMLInputElement>('input[type="checkbox"], input[type="radio"]')) {
        if (!visible(choice)) continue;
        const box = choice.getBoundingClientRect();
        const shorterSide = Math.min(box.width, box.height);
        const longerSide = Math.max(box.width, box.height);
        if (longerSide - shorterSide > tolerance && longerSide / shorterSide > 1.5) {
          add("stretched-choice-control", choice, `${box.width.toFixed(1)} × ${box.height.toFixed(1)}px`);
        }
      }

      const controls = [...root.querySelectorAll<HTMLElement>('button, input:not([type=checkbox]):not([type=radio]), select, textarea')].filter(visible);
      for (const control of controls) {
        const boundary = control.closest(groupSelector);
        if (!boundary || boundary === control || scrollAncestor(control, boundary)) continue;
        const box = control.getBoundingClientRect();
        const bounds = boundary.getBoundingClientRect();
        if (box.left < bounds.left - tolerance || box.right > bounds.right + tolerance) add("control-outside-panel", control, `Outside ${identify(boundary)}`);
      }
      const controlBoxes = new Map(controls.map(control => [control, visibleBox(control, root)]));
      for (let index = 0; index < controls.length; index++) {
        const first = controls[index];
        for (const second of controls.slice(index + 1)) {
          if (first.contains(second) || second.contains(first)) continue;
          const a = controlBoxes.get(first)!;
          const b = controlBoxes.get(second)!;
          if (Math.min(a.right, b.right) - Math.max(a.left, b.left) > tolerance && Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) > tolerance) {
            add("overlapping-controls", first, `Overlaps ${identify(second)} (${(second.getAttribute("aria-label") || second.textContent || "").trim().slice(0, 60)})`);
          }
        }
      }

      const chrome = root.querySelectorAll("button, h1, h2, h3, th, label, legend, dt, .balance-chip, .row-count, .report-count");
      for (const element of chrome) {
        if (!visible(element)) continue;
        for (const node of textNodes(element)) {
          // English words must wrap at word boundaries. User data cells and paths are not scanned.
          for (const match of node.data.matchAll(/[A-Za-z]{4,}/g)) {
            const wordRects = rectsFor(node, match.index, match.index + match[0].length);
            if (new Set(wordRects.map(rect => Math.round(rect.top))).size > 1) add("split-word", element, `Word split across lines: ${match[0]}`);
          }
          for (const match of node.data.matchAll(/[\u3040-\u30ff\u3400-\u9fff]{5,}/g)) {
            const lines = new Map<number, number>();
            for (let offset = 0; offset < match[0].length; offset++) {
              const rect = rectsFor(node, match.index + offset, match.index + offset + 1)[0];
              if (rect) lines.set(Math.round(rect.top), (lines.get(Math.round(rect.top)) ?? 0) + 1);
            }
            if (lines.size >= 3 && Math.max(...lines.values()) <= 2) add("stacked-label", element, "Short Japanese label is compressed to one or two characters per line");
          }
        }
      }
    }
    if (document.documentElement.scrollWidth > document.documentElement.clientWidth + tolerance) {
      add("page-horizontal-overflow", document.documentElement, `${document.documentElement.scrollWidth}px content in ${document.documentElement.clientWidth}px viewport`);
    }
    return issues.filter((issue, index) => issues.findIndex(candidate => JSON.stringify(candidate) === JSON.stringify(issue)) === index);
  });
}
