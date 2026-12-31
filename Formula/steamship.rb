# Written by .github/packages.sh for each release, from the release's own signed checksums.
class Steamship < Formula
  desc "Uploads game builds to Steam with steamcmd, from a terminal, CI or AI app (MCP)"
  homepage "https://github.com/Aureliolo/steamship"
  license any_of: ["MIT", "Apache-2.0"]

  on_macos do
    on_arm do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.4.1/steamship-1.4.1-aarch64-apple-darwin.tar.gz"
      sha256 "63bd33441db18d3be61370c360acb7e41f7d8449278a345b9b8461e579f1f547"
    end
    on_intel do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.4.1/steamship-1.4.1-x86_64-apple-darwin.tar.gz"
      sha256 "a9cc113d6bf0a958ff2185e606db476f8f1cdd0ee23b00629e22ba1a2377b2d9"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.4.1/steamship-1.4.1-x86_64-linux-musl.tar.gz"
      sha256 "d768974e3fdee64f6120929f38474521e5932012f6f995b5e7419961065a0a6b"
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
