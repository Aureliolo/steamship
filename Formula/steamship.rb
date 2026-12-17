# Written by .github/packages.sh for each release, from the release's own signed checksums.
class Steamship < Formula
  desc "Uploads game builds to Steam with Valve's steamcmd"
  homepage "https://github.com/Aureliolo/steamship"
  license any_of: ["MIT", "Apache-2.0"]

  on_macos do
    on_arm do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.0.11/steamship-1.0.11-aarch64-apple-darwin.tar.gz"
      sha256 "b8651e45d7c14f47729c8291fbc490b8d9871c76fa0df9008dd4e88b3a12f0c3"
    end
    on_intel do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.0.11/steamship-1.0.11-x86_64-apple-darwin.tar.gz"
      sha256 "daf3b78ce6239eda3fc615022932aa1ff5a1cc7e60394b4e5a72111919857ed0"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.0.11/steamship-1.0.11-x86_64-linux-musl.tar.gz"
      sha256 "dd19d956f8147d23741d45ca484a10d6111ba7fd5c7545f213edcca745b5db16"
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
