# Written by .github/packages.sh for each release, from the release's own signed checksums.
class Steamship < Formula
  desc "Uploads game builds to Steam with steamcmd, from a terminal, CI or AI app (MCP)"
  homepage "https://github.com/Aureliolo/steamship"
  license any_of: ["MIT", "Apache-2.0"]

  on_macos do
    on_arm do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.5.1/steamship-1.5.1-aarch64-apple-darwin.tar.gz"
      sha256 "fcb05d33e7d2ea8b41dae44e96d1670f0bde35031f38f5903854746097e3e9b8"
    end
    on_intel do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.5.1/steamship-1.5.1-x86_64-apple-darwin.tar.gz"
      sha256 "745df843c9779e7788bde45bbb0ab1fdfc26ac05b716a4d28e37558694439662"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.5.1/steamship-1.5.1-x86_64-linux-musl.tar.gz"
      sha256 "5dcdeefd61af558cb67b8fa322b493ec0c52aa0213d9ff89329d12ec079cdfdb"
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
