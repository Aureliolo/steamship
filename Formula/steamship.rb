# Written by .github/packages.sh for each release, from the release's own signed checksums.
class Steamship < Formula
  desc "Uploads game builds to Steam with Valve's steamcmd"
  homepage "https://github.com/Aureliolo/steamship"
  license any_of: ["MIT", "Apache-2.0"]

  on_macos do
    on_arm do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.0.12/steamship-1.0.12-aarch64-apple-darwin.tar.gz"
      sha256 "d9681f3f3a8a465aa5deafc600879882d9a8a0d46ba89afc1f467397e032f7cb"
    end
    on_intel do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.0.12/steamship-1.0.12-x86_64-apple-darwin.tar.gz"
      sha256 "8c9e40e1bd00870e5a2d71123d77cc38eb2d72838e53a412e84477985892b7ee"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.0.12/steamship-1.0.12-x86_64-linux-musl.tar.gz"
      sha256 "711dea1c79dd9aea528a6a7ad663eb601efa8724d3330dd638a0d7e192765f44"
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
