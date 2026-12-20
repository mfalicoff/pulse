import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

/// The main manifest is the only one a release build merges (the debug and profile ones add to their own builds), so
/// what every build needs is declared there.
void main() {
  final manifest = File('android/app/src/main/AndroidManifest.xml')
      .readAsStringSync();

  bool declares(String permission) => RegExp(
    '<uses-permission\\s+android:name="${RegExp.escape(permission)}"\\s*/>',
  ).hasMatch(manifest.replaceAll(RegExp(r'<!--.*?-->', dotAll: true), ''));

  test('a release build may open connections to the server', () {
    expect(declares('android.permission.INTERNET'), isTrue);
  });
}
