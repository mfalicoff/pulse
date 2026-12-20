/// The settings routes, and the admin's.
abstract final class SettingsRoutes {
  static const settings = '/settings';
  static const account = '/settings/account';
  static const devices = '/settings/devices';
  static const notifications = '/settings/notifications';
  static const units = '/settings/units';
  static const cycle = '/settings/cycle';
  static const export = '/settings/export';
  static const import = '/settings/import';
  static const delete = '/settings/delete';
  static const zones = '/settings/zones';

  /// Users and invites, the admin's only.
  static const admin = '/settings/admin';
}
