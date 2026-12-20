# Kairo Remote (iPad / iPhone)

Phase 3.75 client. For now an empty SwiftUI app: it shows the Kairo Remote screen and does not connect yet.

The Xcode project is generated from `project.yml` with [XcodeGen](https://github.com/yonaskolb/XcodeGen).
GitHub Actions (`.github/workflows/ipad.yml`) builds it on a Mac and uploads an **unsigned** `KairoRemote.ipa`.
An unsigned app cannot be installed on an iPad as is: it has to be signed first (an Apple ID with Xcode or a
sideloading tool, or a paid Apple developer account for TestFlight).
