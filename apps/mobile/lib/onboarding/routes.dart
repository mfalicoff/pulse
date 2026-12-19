/// The onboarding routes: everything a person sees before they are signed in.
abstract final class OnboardingRoutes {
  static const welcome = '/welcome';
  static const server = '/server';
  static const signIn = '/sign-in';

  /// Create an account with an invite code.
  static const create = '/create';

  /// Create the first account on an empty server, which needs no invite and becomes the admin.
  static const createFirst = '/create?first=true';

  static const all = {welcome, server, signIn, create};

  /// Whether [path] is one of the onboarding routes.
  static bool contains(String path) => all.contains(path);
}
