import Testing

@testable import SoyehtClient

private final class MemoryThemePreferenceStore: ThemePreferenceStore {
  private var values: [String: String]

  init(values: [String: String] = [:]) {
    self.values = values
  }

  func string(forKey key: String) -> String? {
    values[key]
  }

  func set(_ value: String, forKey key: String) {
    values[key] = value
  }
}

@Test
@MainActor
func themeStoreSeedsTheDefaultAndRejectsUnknownPersistence() {
  let empty = SoyehtThemeStore(preferences: MemoryThemePreferenceStore())
  let invalid = SoyehtThemeStore(
    preferences: MemoryThemePreferenceStore(
      values: [SoyehtThemeStore.activeThemeKey: "unknown-theme"]))

  #expect(empty.activeTheme == .neoSunriseGold)
  #expect(empty.activeTheme == .seededDefault)
  #expect(invalid.activeTheme == .seededDefault)
}

@Test
@MainActor
func aThemeAPersonAlreadyChoseSurvivesTheChangeOfTheDefault() {
  for theme in TerminalColorTheme.allCases {
    let preferences = MemoryThemePreferenceStore(
      values: [SoyehtThemeStore.activeThemeKey: theme.rawValue])
    #expect(SoyehtThemeStore(preferences: preferences).activeTheme == theme)
  }
  let milk = MemoryThemePreferenceStore(values: [SoyehtThemeStore.activeThemeKey: "neoMilk"])
  #expect(SoyehtThemeStore(preferences: milk).activeTheme == .neoMilk)
}

@Test
@MainActor
func seedingTheDefaultWritesNothing() {
  let preferences = MemoryThemePreferenceStore()
  _ = SoyehtThemeStore(preferences: preferences)
  #expect(preferences.string(forKey: SoyehtThemeStore.activeThemeKey) == nil)
}

@Test
@MainActor
func themeSelectionIsImmediateAndSurvivesStoreRestart() {
  let preferences = MemoryThemePreferenceStore()
  let live = SoyehtThemeStore(preferences: preferences)

  live.select(.neoDeepForest)
  #expect(live.activeTheme == .neoDeepForest)
  #expect(live.activeTheme.palette.isDark)

  let restored = SoyehtThemeStore(preferences: preferences)
  #expect(restored.activeTheme == .neoDeepForest)
}

@Test
@MainActor
func everyClosedThemeCanBecomeActive() {
  let preferences = MemoryThemePreferenceStore()
  let store = SoyehtThemeStore(preferences: preferences)

  for theme in TerminalColorTheme.allCases {
    store.select(theme)
    #expect(store.activeTheme == theme)
    #expect(store.activeTheme.palette == theme.palette)
  }
}

@Test
@MainActor
func theActiveColorsAreKeptForAThemeAndFollowASwitch() {
  let store = SoyehtThemeStore.shared
  let before = store.activeTheme
  defer { store.select(before) }

  store.select(.neoMilk)
  let milk = SoyehtThemeColors.active
  #expect(SoyehtThemeColors.canvas == milk.canvas)
  store.select(.neoDeepForest)
  #expect(SoyehtThemeColors.active.canvas != milk.canvas)
  let forest = SoyehtThemeColorSet(palette: store.activeTheme.palette)
  #expect(SoyehtThemeColors.canvas == forest.canvas)
  store.select(.neoMilk)
  #expect(SoyehtThemeColors.active.canvas == milk.canvas)
}
