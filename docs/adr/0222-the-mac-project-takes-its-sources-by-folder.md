# ADR 0222: The Mac project takes its sources by folder

- Status: accepted
- Date: 2026-12-23

## Context

A Swift file of the Mac app joined the build through four hand-written parts of
`apps/mac/SoyehtMac.xcodeproj/project.pbxproj`: a file reference, a build file, an entry in the
list of the `Sources` group and one in the list of the build phase. Each list was one line, so
any two pull requests that each added a file conflicted, and each landing made the other authors
merge `main` again and repeat the Mac build and tests. The project file is also part of the
editor version (`check_editor_performance.py`), so every added file asked for a new editor
measurement.

## Decision

1. `apps/mac/Sources` is a file-system-synchronized folder (`PBXFileSystemSynchronizedRootGroup`)
   of the app target, and `apps/mac/PerformanceUITests` one of the UI test target. The project has
   `objectVersion` 77, which Xcode 16 and later read; the repository already needs Xcode 26.6.
2. Adding, renaming or deleting a source file does not touch the project file. No folder has a
   membership exception. A file that one of these folders must not build goes outside it.
3. The folders hold Swift files only. Xcode puts any other file it finds in them into the app
   (a note, a `.orig` left by a merge tool, a hidden file other than `.DS_Store`), which the
   hand-written list never did.
4. `check_xcode_project_ids.py` fails on a Swift file listed by hand in a project with such
   folders (what a badly resolved merge leaves behind), on a membership exception (Xcode writes
   one when somebody unticks a file's target, and the file leaves the build with no error), on a
   folder that is not in exactly one target, on a target that names as a folder something else, on a file in a folder that is not Swift, on a folder
   that does not exist, and on a Mac project that no longer has both folders.
5. Resources stay listed: `Resources/Fonts` and `Resources/Assets.xcassets` are already folders
   to the build, so adding a font or an image needs no edit either.
6. Adding, renaming or deleting a Mac file outside the editor's own paths (`editor_path` in
   `check_editor_performance.py`) no longer changes the editor measurement's hash. Before, each
   of these changed the project file and so forced a new measurement, while an edit to such a
   file never did; the measurement now follows the editor's paths for both.

## Not done

The iPhone project still lists its files. Its watch target's sources are inside the phone
target's folder (`apps/ios/Sources/Watch`). One synchronized folder per target needs them moved
out first (for example to `apps/ios/Watch`), since a membership exception for each watch file
would bring back the shared list this decision removes.
