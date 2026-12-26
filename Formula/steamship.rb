# Written by .github/packages.sh for each release, from the release's own signed checksums.
class Steamship < Formula
  desc "Uploads game builds to Steam with steamcmd, from a terminal, CI or AI app (MCP)"
  homepage "https://github.com/Aureliolo/steamship"
  license any_of: ["MIT", "Apache-2.0"]

  on_macos do
    on_arm do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.4.0/steamship-1.4.0-aarch64-apple-darwin.tar.gz"
      sha256 "c16749f20066981512034290d729e13049673068212962ad86a003db1b56bace"
    end
    on_intel do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.4.0/steamship-1.4.0-x86_64-apple-darwin.tar.gz"
      sha256 "946752bb4bb7b2d78899445501b44482bec75a64d5d02ef61b75601ce416615e"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.4.0/steamship-1.4.0-x86_64-linux-musl.tar.gz"
      sha256 "fb4d32b51ea4c25ab4ae9afee2ba55ac558f78548e21f49ccef3610d5c527ae9"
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
