# Written by .github/packages.sh for each release, from the release's own signed checksums.
class Steamship < Formula
  desc "Uploads game builds to Steam with steamcmd, from a terminal, CI or AI app (MCP)"
  homepage "https://github.com/Aureliolo/steamship"
  license any_of: ["MIT", "Apache-2.0"]

  on_macos do
    on_arm do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.5.0/steamship-1.5.0-aarch64-apple-darwin.tar.gz"
      sha256 "bf805ea7054948d03e3f818a8e5b25d6efd5bde440690a76942ee16e1ef8a18d"
    end
    on_intel do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.5.0/steamship-1.5.0-x86_64-apple-darwin.tar.gz"
      sha256 "738f4c9b7e75cd94a0e6a83270be953d18b924f58283e21ac6a49f4bc0b6e6e1"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.5.0/steamship-1.5.0-x86_64-linux-musl.tar.gz"
      sha256 "c1f58c5b24afcdf378787b5e84bbd188acf14d6a875f7b8e60589e7190690b93"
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
