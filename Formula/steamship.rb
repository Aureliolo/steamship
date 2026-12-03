# Written by .github/packages.sh for each release, from the release's own signed checksums.
class Steamship < Formula
  desc "Uploads game builds to Steam with Valve's steamcmd"
  homepage "https://github.com/Aureliolo/steamship"
  license any_of: ["MIT", "Apache-2.0"]

  on_macos do
    on_arm do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.0.10/steamship-1.0.10-aarch64-apple-darwin.tar.gz"
      sha256 "692190a4e48ce161aa3f6250300f78462fccb538828956370f4289e5566039a5"
    end
    on_intel do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.0.10/steamship-1.0.10-x86_64-apple-darwin.tar.gz"
      sha256 "94a654da753c5baafa00413041f387dbc0474f768b42db3ac01880fca8050743"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.0.10/steamship-1.0.10-x86_64-linux-musl.tar.gz"
      sha256 "20d09c2e4b82130d6fe1f555f0441da4a34c2874832c96eac3515f871ec1907d"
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
