# Written by .github/packages.sh for each release, from the release's own signed checksums.
class Steamship < Formula
  desc "Uploads game builds to Steam with Valve's steamcmd"
  homepage "https://github.com/Aureliolo/steamship"
  license any_of: ["MIT", "Apache-2.0"]

  on_macos do
    on_arm do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.2.1/steamship-1.2.1-aarch64-apple-darwin.tar.gz"
      sha256 "e42c4e3ffbaf25787a3e4e6eaa17a6590a87a139634f17115db24c5a8a4ed1cc"
    end
    on_intel do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.2.1/steamship-1.2.1-x86_64-apple-darwin.tar.gz"
      sha256 "3e6b31f7542d406a4f0ef8009724c4175f2a92ec15c85ecba9cba95ed49a18bf"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.2.1/steamship-1.2.1-x86_64-linux-musl.tar.gz"
      sha256 "11f91f8977dcfd3207df5c751a13f284381077213dfba2665e5207c76200bdaf"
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
