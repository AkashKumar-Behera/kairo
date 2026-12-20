import SwiftUI

/// Kairo Remote (Phase 3.75): an empty client for now. Later it connects to Kairo on the Windows laptop over the
/// owner's private network, sends what the owner types or says, and shows Kairo's replies and the laptop screen.
@main
struct KairoRemoteApp: App {
    var body: some Scene {
        WindowGroup { ContentView() }
    }
}

struct ContentView: View {
    @AppStorage("laptopAddress") private var address = ""
    @State private var draft = ""

    var body: some View {
        NavigationStack {
            VStack(spacing: 24) {
                Circle()
                    .strokeBorder(AngularGradient(colors: [.orange, .pink, .purple, .orange], center: .center), lineWidth: 6)
                    .frame(width: 72, height: 72)
                Text("Kairo Remote").font(.largeTitle.bold())
                Text("Not connected. Connecting to the laptop comes in the next step of Phase 3.75.")
                    .font(.callout).foregroundStyle(.secondary).multilineTextAlignment(.center)
                TextField("Laptop address (later)", text: $address)
                    .textFieldStyle(.roundedBorder).frame(maxWidth: 420).disabled(true)
                HStack {
                    TextField("Message Kairo…", text: $draft).textFieldStyle(.roundedBorder)
                    Button("Send") {}.buttonStyle(.borderedProminent).disabled(true)
                }
                .frame(maxWidth: 520)
                Spacer()
            }
            .padding(40)
        }
        .preferredColorScheme(.dark)
    }
}
