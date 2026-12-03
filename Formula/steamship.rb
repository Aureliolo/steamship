# Written by .github/packages.sh for each release, from the release's own signed checksums.
class Steamship < Formula
  desc "Uploads game builds to Steam with Valve's steamcmd"
  homepage "https://github.com/Aureliolo/steamship"
  license any_of: ["MIT", "Apache-2.0"]

  on_macos do
    on_arm do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.0.9/steamship-1.0.9-aarch64-apple-darwin.tar.gz"
      sha256 "492f9d334e3e8373dd28deac0c209c4dcf4ce6182bbbd40d2cba6ab6b1baf692"
    end
    on_intel do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.0.9/steamship-1.0.9-x86_64-apple-darwin.tar.gz"
      sha256 "742e73ec10efacbf484da22253c7768a0dc5525b6d1ca45244d5678b1b6897d0"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/Aureliolo/steamship/releases/download/v1.0.9/steamship-1.0.9-x86_64-linux-musl.tar.gz"
      sha256 "29c1066ef9142a2fd85e90fb3db124dad1ebc48dee9b48a7435cc53203049214"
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
