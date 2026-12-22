# Written by .github/packages.sh for each release, from the release's own signed checksums.
class Steamship < Formula
  desc "Uploads game builds to Steam with Valve's steamcmd"
  homepage "https://github.com/Aureliolo/steamship"
  license any_of: ["MIT", "Apache-2.0"]

  on_macos do
    on_arm do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.2.0/steamship-1.2.0-aarch64-apple-darwin.tar.gz"
      sha256 "30a54999da7300a685e7e5ad7948a855da11a3c20730d21e515870e9f49b4af6"
    end
    on_intel do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.2.0/steamship-1.2.0-x86_64-apple-darwin.tar.gz"
      sha256 "517c116a25b5284ad74945ca11e1b7fc99fd58abdcaa34fa766e340734adcbfc"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.2.0/steamship-1.2.0-x86_64-linux-musl.tar.gz"
      sha256 "ec678955bd66dab2103b3c60bf9c760e84530e8335a0929b5ec1ec790a0690e1"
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
