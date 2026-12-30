{
  stdenv,
  lib,
  runCommand,
  fetchFromGitHub,
  fetchgit,
  tree-sitter,
  includeGrammarIf ? _: true,
  grammarOverlays ? [ ],
  ...
}:
let
  inherit (import ./nix/grammar-sources.nix) languagesConfig gitGrammars fetchArgs;
  lock = lib.importJSON ./nix/grammar-sources.json;
  # If `use-grammars.only` is set, use only those grammars.
  # If `use-grammars.except` is set, use all other grammars.
  # Otherwise use all grammars.
  useGrammar =
    grammar:
    if languagesConfig ? use-grammars.only then
      builtins.elem grammar.name languagesConfig.use-grammars.only
    else if languagesConfig ? use-grammars.except then
      !(builtins.elem grammar.name languagesConfig.use-grammars.except)
    else
      true;
  buildGrammar =
    grammar:
    let
      inherit (grammar) name source;
      locked = lock.${name} or { };
      args = fetchArgs source;
      common = {
        # Reuse source paths already fetched by builtins.fetchTree.
        name = "source";
        hash = locked.narHash;
        inherit (source) rev;
      };
      src =
        if args.type == "github" then
          fetchFromGitHub (common // { inherit (args) owner repo; })
        else
          fetchgit (
            common
            // {
              inherit (args) url;
              fetchSubmodules = false;
            }
          );
    in
    if locked.source or null != source then
      throw "Missing or outdated Nix grammar source for ${name}. Run ./nix/update-grammars."
    else
      tree-sitter.passthru.buildGrammar {
        language = name;
        version = "${locked.version}+${builtins.substring 0 7 source.rev}";
        inherit src;
        location = source.subpath or null;
      };
  grammarsToBuild = builtins.filter (g: useGrammar g && includeGrammarIf g) gitGrammars;
  builtGrammars = builtins.map (grammar: {
    inherit (grammar) name;
    value = buildGrammar grammar;
  }) grammarsToBuild;
  extensibleGrammars = lib.makeExtensible (self: builtins.listToAttrs builtGrammars);
  overlaidGrammars = lib.pipe extensibleGrammars (
    builtins.map (overlay: grammar: grammar.extend overlay) grammarOverlays
  );
  linkedGrammars = lib.filterAttrs (n: v: lib.isDerivation v) overlaidGrammars;
  sharedLibExtension = stdenv.hostPlatform.extensions.sharedLibrary;
  grammarLinks = lib.mapAttrsToList (
    name: artifact:
    "ln -s ${artifact}/${artifact.passthru.SHARED_LIB or "parser"} $out/${name}${sharedLibExtension}"
  ) linkedGrammars;
in
runCommand "consolidated-helix-grammars"
  {
    passthru.names = builtins.attrNames linkedGrammars;
  }
  ''
    mkdir -p $out
    ${builtins.concatStringsSep "\n" grammarLinks}
  ''
