import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';

/// Runs before every test file: the phone's time zone channel answers with none, so the app falls back to the
/// test clock's fixed-offset zone, and a widget test isn't left waiting on a platform that isn't there. A test of
/// the zone itself sets its own answer.
Future<void> testExecutable(FutureOr<void> Function() testMain) async {
  TestWidgetsFlutterBinding.ensureInitialized();
  TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
      .setMockMethodCallHandler(
        const MethodChannel('pulse/time_zone'),
        (call) async => null,
      );
  await testMain();
}
