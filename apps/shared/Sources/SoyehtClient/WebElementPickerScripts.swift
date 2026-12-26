import SoyehtProtocol

#if os(macOS)
  import CoreGraphics
#endif

/// The scripts of Pick element, which run in the isolated world of a web pane (ADR 0109). They
/// live here, not in the Mac target, so a test loads them into a real web view.
///
/// The picker highlights the element under the pointer with an inline outline. That outline is the
/// picker's own and never part of what a person picked: the element is read as the page has it.
public enum WebElementPickerScripts {
  #if os(macOS)
    /// The view-point crop around a picked element's CSS-pixel viewport rectangle, clipped to
    /// `bounds`.
    public static func cropRect(
      for viewportRect: WebRect, zoom: Double, in bounds: CGRect, padding: CGFloat = 16
    ) -> CGRect? {
      let scale = CGFloat(zoom)
      let requested = CGRect(
        x: CGFloat(viewportRect.x) * scale - padding,
        y: CGFloat(viewportRect.y) * scale - padding,
        width: CGFloat(viewportRect.width) * scale + padding * 2,
        height: CGFloat(viewportRect.height) * scale + padding * 2)
      let rect = requested.intersection(bounds)
      return !rect.isNull && rect.width > 0 && rect.height > 0 ? rect : nil
    }
  #endif

  public static let componentScript = #"""
    let element = null;
    try { element = document.querySelector(selector); } catch (_) { return null; }
    if (!element) return null;
    const cut = (value, bytes) => String(value).slice(0, Math.floor(bytes / 4));
    const component = () => {
      const keys = Object.getOwnPropertyNames(element);
      const fiberKey = keys.find(key => key.startsWith("__reactFiber$"));
      if (fiberKey) {
        for (let fiber = element[fiberKey]; fiber; fiber = fiber.return) {
          const type = fiber.elementType || fiber.type;
          const name = type?.displayName || type?.name;
          const source = fiber._debugSource;
          if (name) return {framework:"React",component:cut(String(name),\#(ProtocolLimits.webPartBytes)),
            ...(source?.fileName ? {sourceFile:cut(String(source.fileName),\#(ProtocolLimits.webFieldBytes))} : {}),
            ...(source?.lineNumber > 0 ? {line:Math.min(4294967295,source.lineNumber)} : {})};
        }
      }
      const vue = element.__vueParentComponent;
      const inspector = element.getAttribute("data-v-inspector");
      if (vue || inspector) {
        const file = vue?.type?.__file || inspector?.replace(/:\d+:\d+$/, "");
        const line = inspector?.match(/:(\d+):\d+$/)?.[1];
        return {framework:"Vue",component:cut(String(vue?.type?.name || file?.split("/").pop() || "component"),\#(ProtocolLimits.webPartBytes)),
          ...(file ? {sourceFile:cut(String(file),\#(ProtocolLimits.webFieldBytes))} : {}),
          ...(line ? {line:Number(line)} : {})};
      }
      const svelte = element.__svelte_meta;
      if (svelte) return {framework:"Svelte",component:cut(String(svelte.component || "component"),\#(ProtocolLimits.webPartBytes)),
        ...(svelte.loc?.file ? {sourceFile:cut(String(svelte.loc.file),\#(ProtocolLimits.webFieldBytes))} : {}),
        ...(svelte.loc?.line > 0 ? {line:Number(svelte.loc.line)} : {})};
      return null;
    };
    return JSON.stringify(component());
    """#

  public static let drainScript = #"""
    return JSON.stringify(globalThis.__soyehtPicker?.drain() || []);
    """#

  public static let removeScript = #"""
    globalThis.__soyehtPicker?.remove();
    delete globalThis.__soyehtPicker;
    return true;
    """#

  public static let installScript = #"""
    globalThis.__soyehtPicker?.remove();
    const queue = [];
    let hovered = null;
    let oldOutline = "";
    let oldOffset = "";
    let hadStyle = false;
    const bytes = (value, limit) => {
      const encoder = new TextEncoder();
      if (encoder.encode(value).byteLength <= limit) return value;
      let low = 0, high = value.length;
      while (low < high) {
        const mid = Math.ceil((low + high) / 2);
        if (encoder.encode(value.slice(0, mid)).byteLength <= limit) low = mid;
        else high = mid - 1;
      }
      return value.slice(0, low);
    };
    const escape = value => CSS.escape(String(value));
    const unique = selector => {
      try { return document.querySelectorAll(selector).length === 1; }
      catch (_) { return false; }
    };
    const selector = element => {
      if (element.id) {
        const candidate = `#${escape(element.id)}`;
        if (unique(candidate)) return candidate;
      }
      const parts = [];
      for (let node = element; node && node.nodeType === 1; node = node.parentElement) {
        let part = node.tagName.toLowerCase();
        const classes = Array.from(node.classList).slice(0, 4).map(value => `.${escape(value)}`);
        if (classes.length) part += classes.join("");
        let candidate = [part, ...parts].join(" > ");
        if (!unique(candidate)) {
          const siblings = node.parentElement
            ? Array.from(node.parentElement.children).filter(value => value.tagName === node.tagName)
            : [];
          if (siblings.length > 1) part += `:nth-of-type(${siblings.indexOf(node) + 1})`;
          candidate = [part, ...parts].join(" > ");
        }
        parts.unshift(part);
        if (unique(candidate)) return candidate;
      }
      return parts.join(" > ");
    };
    const path = element => {
      const parts = [];
      for (let node = element; node && node.nodeType === 1; node = node.parentElement) {
        parts.unshift(bytes(node.tagName.toLowerCase() + Array.from(node.classList).slice(0, 6)
          .map(value => `.${value}`).join(""), \#(ProtocolLimits.webPartBytes)));
      }
      return parts.slice(-64);
    };
    const role = element => element.getAttribute("role") || ({A:"link",BUTTON:"button",
      INPUT:element.type === "checkbox" ? "checkbox" : "textbox",SELECT:"combobox",
      TEXTAREA:"textbox",SUMMARY:"button"}[element.tagName] || element.tagName.toLowerCase());
    const accessibility = element => ({
      role: bytes(role(element), \#(ProtocolLimits.webTokenBytes)),
      name: bytes(String(element.getAttribute("aria-label") || element.alt || element.title ||
        element.innerText || "").trim(), \#(ProtocolLimits.webLabelBytes)),
      state: bytes([
        element.disabled ? "disabled" : "enabled",
        element.checked === true ? "checked" : "",
        element.selected === true ? "selected" : "",
        element.required === true ? "required" : "",
        element.getAttribute("aria-expanded") ? `expanded=${element.getAttribute("aria-expanded")}` : "",
        element.getAttribute("aria-invalid") ? `invalid=${element.getAttribute("aria-invalid")}` : ""
      ].filter(Boolean).join(" "), \#(ProtocolLimits.webLabelBytes))
    });
    const capture = element => {
      const style = getComputedStyle(element);
      const rect = element.getBoundingClientRect();
      const bounded = value => Math.max(-2147483648, Math.min(2147483647, Math.round(value)));
      const size = value => Math.max(0, Math.min(\#(ProtocolLimits.webExtentMax), Math.round(value)));
      return {
        selector: bytes(selector(element), \#(ProtocolLimits.webFieldBytes)), path: path(element),
        outerHtml: bytes(element.outerHTML || "", \#(ProtocolLimits.webOuterHtmlBytes)),
        styles: {boxSizing:bytes(style.boxSizing,\#(ProtocolLimits.webTokenBytes)),color:bytes(style.color,\#(ProtocolLimits.webTokenBytes)),
          background:bytes(style.background,\#(ProtocolLimits.webPartBytes)),font:bytes(style.font,\#(ProtocolLimits.webPartBytes)),
          border:bytes(style.border,\#(ProtocolLimits.webPartBytes)),borderRadius:bytes(style.borderRadius,\#(ProtocolLimits.webTokenBytes)),
          display:bytes(style.display,\#(ProtocolLimits.webTokenBytes)),position:bytes(style.position,\#(ProtocolLimits.webTokenBytes))},
        accessibility: accessibility(element),
        viewportRect:{x:bounded(rect.x),y:bounded(rect.y),width:size(rect.width),height:size(rect.height)},
        pageRect:{x:bounded(rect.x + scrollX),y:bounded(rect.y + scrollY),width:size(rect.width),height:size(rect.height)}
      };
    };
    const restore = () => {
      if (!hovered) return;
      hovered.style.outline = oldOutline;
      hovered.style.outlineOffset = oldOffset;
      if (hadStyle === false && hovered.getAttribute("style") === "") hovered.removeAttribute("style");
      hovered = null;
    };
    const move = event => {
      if (!(event.target instanceof Element) || event.target === hovered) return;
      restore(); hovered = event.target; oldOutline = hovered.style.outline;
      oldOffset = hovered.style.outlineOffset; hadStyle = hovered.hasAttribute("style");
      hovered.style.outline = "2px solid #5B7CFA"; hovered.style.outlineOffset = "2px";
    };
    const click = event => {
      event.preventDefault(); event.stopPropagation(); event.stopImmediatePropagation();
      if (!(event.target instanceof Element) || queue.length >= 20) return;
      restore();
      queue.push({kind:"picked",element:capture(event.target)});
      if (!event.shiftKey) { queue.push({kind:"finished"}); picker.remove(); }
    };
    const key = event => {
      if (event.key !== "Escape") return;
      event.preventDefault(); event.stopPropagation(); event.stopImmediatePropagation();
      queue.push({kind:"cancelled"}); picker.remove();
    };
    const picker = {
      drain() { return queue.splice(0, queue.length); },
      remove() { restore(); document.removeEventListener("pointerover",move,true);
        document.removeEventListener("click",click,true); document.removeEventListener("keydown",key,true); }
    };
    document.addEventListener("pointerover",move,true);
    document.addEventListener("click",click,true);
    document.addEventListener("keydown",key,true);
    globalThis.__soyehtPicker = picker;
    return true;
    """#
}
