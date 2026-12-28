#if os(macOS)
  import WebKit

  /// Where the app runs its own scripts in a web pane.
  ///
  /// An isolated content world has its own JavaScript globals and wrappers over the same
  /// document: the page cannot see a global, a patched function or a handler that lives there
  /// (ADR 0109). Only a feature that must change or read the page's own objects, such as
  /// `web.evaluate`, runs in `WKContentWorld.page`.
  @MainActor public enum WebPageWorld {
    public static let isolated = WKContentWorld.world(name: "com.soyeht.web")
  }
#endif

/// Shared JavaScript helpers injected into web pane scripts.
enum WebScriptBounds {
  /// Cuts a string at a whole Unicode code point within `limit` UTF-8 bytes so neither surrogate
  /// pairs nor multi-byte sequences are split. Half of a surrogate pair that the page itself holds
  /// is left out: it is not text, and the decoder of the answer refuses the whole answer for it.
  static let utf8Prefix = #"""
    const utf8Prefix = (value, limit) => {
      const text = String(value).replace(/\p{Cs}/gu, "");
      if (limit <= 0) return "";
      if (text.length * 3 <= limit) return text;
      let used = 0, end = 0;
      for (const ch of text) {
        const code = ch.codePointAt(0);
        const size = code < 0x80 ? 1 : code < 0x800 ? 2 : code < 0x10000 ? 3 : 4;
        if (used + size > limit) break;
        used += size;
        end += ch.length;
      }
      return text.slice(0, end);
    };
    """#
}
