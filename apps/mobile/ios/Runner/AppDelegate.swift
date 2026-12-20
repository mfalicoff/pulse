import Flutter
import UIKit
import workmanager_apple

@main
@objc class AppDelegate: FlutterAppDelegate, FlutterImplicitEngineDelegate {
  override func application(
    _ application: UIApplication,
    didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]?
  ) -> Bool {
    // The background health upload (lib/health/background_sync.dart). BGTaskScheduler only hands a task to an app
    // that registered its handler before launching finished, so it is registered here, not from Dart. The task runs
    // in its own engine, which gets the app's plugins (the health store, the keychain, the files).
    WorkmanagerPlugin.setPluginRegistrantCallback { registry in
      GeneratedPluginRegistrant.register(with: registry)
    }
    WorkmanagerPlugin.registerPeriodicTask(
      withIdentifier: "com.mfalicoff.pulse.health-sync",
      // healthSyncFrequency: the earliest the next run may start. iOS decides when it actually runs.
      earliestBeginInSeconds: NSNumber(value: 3 * 60 * 60)
    )
    return super.application(application, didFinishLaunchingWithOptions: launchOptions)
  }

  func didInitializeImplicitFlutterEngine(_ engineBridge: FlutterImplicitEngineBridge) {
    GeneratedPluginRegistrant.register(with: engineBridge.pluginRegistry)
  }
}
