// Stand-in for the canvas runtime (`support.js`), which the canvas export doesn't include. It renders one artboard
// from `design/source/screens` the way the canvas shows it, so `scripts/design_cards.py` can capture it.
//
// It supports what the artboards use: `{{expression}}` in text and attributes, `<sc-for list as>`, `<sc-if value>`,
// `<dc-import name ...props>`, `<helmet>` and a `Component extends DCLogic` class with `renderVals()`, `this.props`,
// `this.state` and `setState()`. The card's state and props come from `window.__card`, which the script sets before
// this file runs:
//
//   { state: {...}, props: {...}, theme: "dark" | "light", imports: { TabBar: "<artboard html>" },
//     colors: { "#rrggbb": { "light": "#rrggbbaa", "token": "name" } }, light: { ... } }
//
// Animations are frozen at their final frame, as with reduced motion: a card shows a screen at rest. In the light
// theme, every colour the artboard takes from a dark token is swapped for the same token's light value (see
// `design/cards/README.md`, "Light theme").
(() => {
  const card = window.__card || {};

  class DCLogic {
    constructor(props, state) {
      this.props = props || {};
      this.state = state && Object.keys(state).length ? state : undefined;
    }
    setState(next) {
      this.state = next;
    }
  }

  const EXPR = /\{\{([\s\S]*?)\}\}/g;
  const evaluate = (expr, scope) => new Function("scope", `with (scope) { return (${expr}); }`)(scope);
  const interpolate = (text, scope) => {
    const whole = text.match(/^\{\{([\s\S]*?)\}\}$/);
    if (whole) return evaluate(whole[1], scope);
    return text.replace(EXPR, (_, expr) => {
      const value = evaluate(expr, scope);
      return value === undefined || value === null ? "" : String(value);
    });
  };

  const componentFrom = (doc) => {
    const script = doc.querySelector("script[data-dc-script]");
    if (!script) return { Component: DCLogic, defaults: {} };
    const Component = new Function("DCLogic", `${script.textContent}\nreturn Component;`)(DCLogic);
    const meta = JSON.parse(script.getAttribute("data-props") || "{}");
    const defaults = {};
    for (const [key, spec] of Object.entries(meta)) {
      if (!key.startsWith("$") && spec && "default" in spec) defaults[key] = spec.default;
    }
    return { Component, defaults };
  };

  const helmets = new Set();
  const mountHelmet = (template) => {
    const helmet = template.querySelector(":scope > helmet");
    if (!helmet) return;
    for (const node of [...helmet.children]) {
      const key = node.outerHTML;
      if (helmets.has(key)) continue;
      helmets.add(key);
      document.head.appendChild(node.cloneNode(true));
    }
  };

  const renderComponent = (doc, props, state) => {
    const { Component, defaults } = componentFrom(doc);
    const instance = new Component(Object.assign({}, defaults, props), state);
    const template = doc.querySelector("x-dc");
    mountHelmet(template);
    const scope = instance.renderVals ? instance.renderVals() : {};
    const out = document.createDocumentFragment();
    for (const child of template.childNodes) {
      if (child.nodeType === 1 && child.localName === "helmet") continue;
      renderNode(child, scope, out);
    }
    return out;
  };

  const importDocs = {};
  const importDoc = (name) => {
    if (!importDocs[name]) {
      const html = (card.imports || {})[name];
      if (!html) throw new Error(`dc-import ${name}: not passed to the renderer`);
      importDocs[name] = new DOMParser().parseFromString(html, "text/html");
    }
    return importDocs[name];
  };

  const renderNode = (node, scope, parent) => {
    if (node.nodeType === 3) {
      parent.appendChild(document.createTextNode(interpolate(node.data, scope)));
      return;
    }
    if (node.nodeType !== 1) return;
    const tag = node.localName;
    if (tag === "sc-for") {
      const list = interpolate(node.getAttribute("list"), scope) || [];
      const as = node.getAttribute("as") || "item";
      list.forEach((item, index) => {
        const inner = Object.assign(Object.create(scope), { [as]: item, index });
        for (const child of node.childNodes) renderNode(child, inner, parent);
      });
      return;
    }
    if (tag === "sc-if") {
      if (interpolate(node.getAttribute("value"), scope)) {
        for (const child of node.childNodes) renderNode(child, scope, parent);
      }
      return;
    }
    if (tag === "dc-import") {
      const props = {};
      for (const attr of node.attributes) {
        if (attr.name === "name" || attr.name.startsWith("hint-")) continue;
        props[attr.name] = interpolate(attr.value, scope);
      }
      parent.appendChild(renderComponent(importDoc(node.getAttribute("name")), props, undefined));
      return;
    }
    const element = node.namespaceURI === "http://www.w3.org/1999/xhtml"
      ? document.createElement(tag)
      : document.createElementNS(node.namespaceURI, node.tagName);
    for (const attr of node.attributes) {
      if (/^on/i.test(attr.name) || attr.name.startsWith("hint-")) continue;
      const value = interpolate(attr.value, scope);
      if (value === undefined || value === null || value === false) continue;
      element.setAttribute(attr.name, String(value));
    }
    for (const child of node.childNodes) renderNode(child, scope, element);
    parent.appendChild(element);
  };

  // Light theme: swap dark token values for light ones, by CSS property where one dark value backs two tokens.
  const hex2 = (n) => n.toString(16).padStart(2, "0");
  const toHex = (r, g, b) => `#${hex2(r)}${hex2(g)}${hex2(b)}`;
  const rgbaOf = (hex8, alpha) => {
    const n = parseInt(hex8.slice(1, 7), 16);
    const a = alpha === undefined ? parseInt(hex8.slice(7, 9) || "ff", 16) / 255 : alpha;
    return `rgba(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255}, ${+a.toFixed(3)})`;
  };
  const light = card.light || {};
  const swap = (property, hex, alpha) => {
    const prop = property.trim().toLowerCase();
    if (hex === "#000000") {
      // Pure black only appears as a sheet shadow or a scrim.
      return prop.includes("shadow") ? light.shadow : light.scrim;
    }
    let entry = (card.colors || {})[hex];
    if (!entry) return null;
    if (entry.byProperty && entry.byProperty[prop]) entry = entry.byProperty[prop];
    const base = entry.light;
    return alpha === undefined ? rgbaOf(base) : rgbaOf(base, alpha);
  };
  const COLOR = /#([0-9a-fA-F]{6}|[0-9a-fA-F]{3})\b|rgba?\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)\s*(?:,\s*([\d.]+)\s*)?\)/g;
  const themeValue = (property, value) =>
    value.replace(COLOR, (match, hex, r, g, b, a) => {
      let key;
      if (hex) {
        const h = hex.length === 3 ? [...hex].map((c) => c + c).join("") : hex;
        key = `#${h.toLowerCase()}`;
      } else {
        key = toHex(+r, +g, +b);
      }
      return swap(property, key, a === undefined ? undefined : +a) || match;
    });
  const themeDeclarations = (text) =>
    text
      .split(";")
      .map((decl) => {
        const i = decl.indexOf(":");
        return i < 0 ? decl : decl.slice(0, i + 1) + themeValue(decl.slice(0, i), decl.slice(i + 1));
      })
      .join(";");
  const themeCss = (css) => css.replace(/\{([^{}]*)\}/g, (_, body) => `{${themeDeclarations(body)}}`);
  const SVG_PAINT = ["fill", "stroke", "stop-color", "flood-color"];

  const applyLight = (root) => {
    for (const style of document.head.querySelectorAll("style")) style.textContent = themeCss(style.textContent);
    for (const element of root.querySelectorAll("*")) {
      const style = element.getAttribute("style");
      if (style) element.setAttribute("style", themeDeclarations(style));
      for (const attr of SVG_PAINT) {
        const value = element.getAttribute(attr);
        if (value) element.setAttribute(attr, themeValue(attr, value));
      }
    }
    // Brand book: "Cards are flat: a 1px line border in light theme, none in dark." A card is a rounded surface-1
    // block with no shadow (sheets and the tab bar carry the sheet shadow instead). Inset, so nothing moves.
    for (const element of root.querySelectorAll("*")) {
      const cs = getComputedStyle(element);
      if (cs.backgroundColor !== light.surface1Css) continue;
      if (parseFloat(cs.borderTopLeftRadius) === 0 || cs.boxShadow !== "none") continue;
      element.style.boxShadow = `inset 0 0 0 1px ${light.lineCss}`;
    }
  };

  const FREEZE = `*, *::before, *::after {
    animation-delay: -600s !important; animation-play-state: paused !important;
    transition: none !important; caret-color: transparent !important; }`;

  const render = async () => {
    const template = document.querySelector("x-dc");
    const fragment = renderComponent(document, card.props || {}, card.state || {});
    const host = document.createElement("div");
    host.id = "card";
    host.style.display = "inline-block";
    host.appendChild(fragment);
    template.replaceWith(host);
    const freeze = document.createElement("style");
    freeze.textContent = FREEZE;
    document.head.appendChild(freeze);
    if (card.theme === "light") applyLight(document.body);
    await document.fonts.ready;
    window.__cardReady = true;
  };

  window.DCLogic = DCLogic;
  document.addEventListener("DOMContentLoaded", () => {
    render().catch((error) => {
      window.__cardError = String((error && error.stack) || error);
    });
  });
})();
