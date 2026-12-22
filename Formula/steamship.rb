# Written by .github/packages.sh for each release, from the release's own signed checksums.
class Steamship < Formula
  desc "Uploads game builds to Steam with Valve's steamcmd"
  homepage "https://github.com/Aureliolo/steamship"
  license any_of: ["MIT", "Apache-2.0"]

  on_macos do
    on_arm do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.1.0/steamship-1.1.0-aarch64-apple-darwin.tar.gz"
      sha256 "765c5efc8302a6e0a6a0a4b4f15d00d63433d02b7ec5be54596eb4f56fee897d"
    end
    on_intel do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.1.0/steamship-1.1.0-x86_64-apple-darwin.tar.gz"
      sha256 "9e8608b7b686ae606436600e7796f0b0817aed04547f2cb45fb8f3abcf697984"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.1.0/steamship-1.1.0-x86_64-linux-musl.tar.gz"
      sha256 "baf0ba27f17bbb04f08e76c7854d0f2642209e647f1dc7630454735f85fb85a2"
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
