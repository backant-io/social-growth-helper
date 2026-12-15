#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
version=8.30.1
case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) build=darwin_arm64 sum=b40ab0ae55c505963e365f271a8d3846efbc170aa17f2607f13df610a9aeb6a5 ;;
  Darwin-x86_64) build=darwin_x64 sum=dfe101a4db2255fc85120ac7f3d25e4342c3c20cf749f2c20a18081af1952709 ;;
  Linux-x86_64) build=linux_x64 sum=551f6fc83ea457d62a0d98237cbad105af8d557003051f41f3e7ca7b3f2470eb ;;
  *) echo "No gitleaks build for this computer." && exit 127 ;;
esac

dir=node_modules/.cache/gitleaks-$version
if [ ! -x "$dir/gitleaks" ]; then
  mkdir -p "$dir"
  curl -fsSL -o "$dir/archive.tar.gz" "https://github.com/gitleaks/gitleaks/releases/download/v$version/gitleaks_${version}_$build.tar.gz"
  echo "$sum  $dir/archive.tar.gz" | shasum -a 256 -c -
  tar xzf "$dir/archive.tar.gz" -C "$dir" gitleaks
fi

scan=("$dir/gitleaks" --redact=100 --no-banner --no-color -v)
"${scan[@]}" git --log-opts=HEAD .
git diff HEAD | "${scan[@]}" stdin
