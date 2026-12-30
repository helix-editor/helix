let
  languagesConfig = builtins.fromTOML (builtins.readFile ../languages.toml);
  gitGrammars = builtins.filter (g: g ? source.git && g ? source.rev) languagesConfig.grammar;

  # Use GitHub archives where possible, Git without submodules elsewhere.
  # Keep the updater's fetchTree and the package's fixed-output fetchers in sync.
  fetchArgs =
    source:
    let
      github = builtins.match "https://github\\.com/([^/]+)/([^/]+)/?" source.git;
    in
    if github != null then
      {
        type = "github";
        owner = builtins.elemAt github 0;
        repo = builtins.elemAt github 1;
        inherit (source) rev;
      }
    else
      {
        type = "git";
        url = source.git;
        inherit (source) rev;
        ref = source.ref or "HEAD";
        shallow = true;
      };

in
{
  inherit languagesConfig gitGrammars fetchArgs;

  # Only ./update-grammars evaluates this attribute. Reuse unchanged entries
  # so updating a single grammar never depends on unrelated hosts.
  updatedLock =
    let
      old =
        if builtins.pathExists ./grammar-sources.json then
          builtins.fromJSON (builtins.readFile ./grammar-sources.json)
        else
          { };
      update =
        { name, source, ... }:
        let
          tree = builtins.fetchTree (fetchArgs source);
          # buildGrammar checks this version at build time.
          json = "${tree}/${source.subpath or "."}/tree-sitter.json";
        in
        {
          inherit name;
          value =
            if old.${name}.source or null == source then
              old.${name}
            else
              {
                inherit source;
                inherit (tree) narHash;
                version =
                  if builtins.pathExists json then
                    (builtins.fromJSON (builtins.readFile json)).metadata.version or "0"
                  else
                    "0";
              };
        };
    in
    builtins.listToAttrs (map update gitGrammars);
}
