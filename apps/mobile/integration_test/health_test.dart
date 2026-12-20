// The health store's channel on a device: run with `flutter test integration_test -d <device>`. On iOS it proves
// the HealthKit side of `pulse/health` is registered and answers (a missing plugin reads as unavailable), and that
// the background upload is wired. It reads no health data.
import 'dart:io' show Platform;

import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:pulse/health/background_sync.dart';
import 'package:pulse_health/pulse_health.dart';

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('HealthKit answers on the pulse/health channel', (tester) async {
    expect(await const PulseHealth().status(), HealthStoreStatus.available);
    expect(backgroundSyncSupported, isTrue);
  }, skip: !Platform.isIOS);
}
