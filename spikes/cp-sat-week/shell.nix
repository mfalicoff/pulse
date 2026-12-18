# The spike's toolchain: Rust, and the OR-Tools C++ library the `cp_sat` crate links, with the protobuf and abseil
# that this OR-Tools was built against (their headers must match its own). `nix-shell` from this folder.
{
  pkgs ? import <nixpkgs> { },
}:
let
  ortools = pkgs.or-tools;
  dep = prefix: pkgs.lib.findFirst (p: pkgs.lib.hasPrefix prefix p.name) null ortools.propagatedBuildInputs;
  protobuf = dep "protobuf-";
  abseil = dep "abseil-cpp-";
in
pkgs.mkShell {
  packages = [
    pkgs.cargo
    pkgs.rustc
    pkgs.clippy
    pkgs.rustfmt
  ];
  # Only this OR-Tools' own protobuf and abseil: another protobuf's headers on the include path break the build.
  buildInputs = [
    protobuf
    abseil
  ];
  ORTOOLS_PREFIX = "${ortools}";
  RUSTFLAGS = "-C link-arg=-Wl,-rpath,${protobuf.lib}/lib";
  # The crate's build.rs compiles its C++ wrapper with -std=c++17, but this abseil was built for C++20 (it uses
  # std::weak_ordering in its headers): the later flag wins.
  CXXFLAGS = "-std=c++20";
  # For prost-build, which only reads the crate's .proto files.
  PROTOC = "${protobuf.out}/bin/protoc";
}
