import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import 'app.dart';
import 'health/background_sync.dart';

void main() {
  WidgetsFlutterBinding.ensureInitialized();
  LicenseRegistry.addLicense(_fontLicenses);
  // The background upload; a failure to schedule it leaves the upload on app open.
  unawaited(scheduleBackgroundSync().onError<Object>((_, _) {}));
  runApp(const ProviderScope(child: PulseApp()));
}

/// The bundled fonts are under the SIL Open Font License, which asks for the licence to ship with them.
Stream<LicenseEntry> _fontLicenses() async* {
  for (final (family, file) in [
    ('Inter', 'Inter'),
    ('Space Grotesk', 'SpaceGrotesk'),
  ]) {
    yield LicenseEntryWithLineBreaks([
      family,
    ], await rootBundle.loadString('assets/fonts/$file-OFL.txt'));
  }
}
