# Written by .github/packages.sh for each release, from the release's own signed checksums.
class Steamship < Formula
  desc "Uploads game builds to Steam with steamcmd, from a terminal, CI or AI app (MCP)"
  homepage "https://github.com/Aureliolo/steamship"
  license any_of: ["MIT", "Apache-2.0"]

  on_macos do
    on_arm do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.5.2/steamship-1.5.2-aarch64-apple-darwin.tar.gz"
      sha256 "f11241a50835e51af76be07cfc9b92a8bea843db789aa406df7a9d90a4879f1c"
    end
    on_intel do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.5.2/steamship-1.5.2-x86_64-apple-darwin.tar.gz"
      sha256 "027806facb8619c7196450b15c38cfa04ed215be492a95c36407ac1397bb55b5"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.5.2/steamship-1.5.2-x86_64-linux-musl.tar.gz"
      sha256 "aa3c41d78cb3256c807b9acf3bc52a206b65e71d622ca103e55fdc106a50a3ca"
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
