#if canImport(SwiftUI)
import C41UI
import SwiftUI

@main
struct C41App: App {
    init() {
        #if DEBUG
        DemoLibrary.prepareIfRequested()
        #endif
    }

    var body: some Scene {
        WindowGroup {
            RootView()
        }
    }
}
#endif
