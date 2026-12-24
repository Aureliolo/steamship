# Written by .github/packages.sh for each release, from the release's own signed checksums.
class Steamship < Formula
  desc "Uploads game builds to Steam with Valve's steamcmd"
  homepage "https://github.com/Aureliolo/steamship"
  license any_of: ["MIT", "Apache-2.0"]

  on_macos do
    on_arm do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.3.0/steamship-1.3.0-aarch64-apple-darwin.tar.gz"
      sha256 "d362f18b64d3bf64d7cd05f1b0454c9c2ddb2bf846dedaa3942d2df7617d025f"
    end
    on_intel do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.3.0/steamship-1.3.0-x86_64-apple-darwin.tar.gz"
      sha256 "ccc36c46302f7de5763be7d77f91b02aaaac045a9d3096794199733acf3a1575"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.3.0/steamship-1.3.0-x86_64-linux-musl.tar.gz"
      sha256 "dbacf1ca96efddea02a954a5960049a9b21a9579f113901f6c8dfa946fbc9cb6"
    end
  end

  def install
    bin.install "steamship"
    man1.install Dir["man/*.1"]
    bash_completion.install "completions/steamship.bash" => "steamship"
    zsh_completion.install "completions/_steamship"
    fish_completion.install "completions/steamship.fish"
  end

  test do
    assert_equal "steamship #{version}", shell_output("#{bin}/steamship --version").strip
  end
end
