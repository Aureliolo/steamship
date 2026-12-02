# Written by .github/packages.sh for each release, from the release's own signed checksums.
class Steamship < Formula
  desc "Uploads game builds to Steam with Valve's steamcmd"
  homepage "https://github.com/Aureliolo/steamship"
  license any_of: ["MIT", "Apache-2.0"]

  on_macos do
    on_arm do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.0.8/steamship-1.0.8-aarch64-apple-darwin.tar.gz"
      sha256 "bad55682526c791ff27af01cc46f2ae5609805cc4498bca700c6d06f62f93c1c"
    end
    on_intel do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.0.8/steamship-1.0.8-x86_64-apple-darwin.tar.gz"
      sha256 "e4a3e78068b62f30b4114cdeafe10487a7c15c437a740e995c4cb0e16e80048b"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.0.8/steamship-1.0.8-x86_64-linux-musl.tar.gz"
      sha256 "6bf312d4075517dae5cbdc052038a824b2af406e28c3b26ecdf2cadb8cfb22f9"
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
