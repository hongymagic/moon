# Embedded bar fonts

Moon embeds two unmodified fonts from [Nerd Fonts v3.5.1](https://github.com/ryanoasis/nerd-fonts/releases/tag/v3.5.1).

| Font | Upstream file | SHA-256 |
| --- | --- | --- |
| Default text | [JetBrainsMonoNerdFont-Regular.ttf](https://github.com/ryanoasis/nerd-fonts/blob/v3.5.1/patched-fonts/JetBrainsMono/Ligatures/JetBrainsMonoNerdFont-Regular.ttf) | `1c680e8cde9fcf8b88a5605ce8d1fb94dd3fb15841f7ca7bf4c55664855e5611` |
| Private-use icons | [SymbolsNerdFont-Regular.ttf](https://github.com/ryanoasis/nerd-fonts/blob/v3.5.1/patched-fonts/NerdFontsSymbolsOnly/SymbolsNerdFont-Regular.ttf) | `2839f0a572d4559f3f17a6fb74b8772e183f0c0a47150998ab194932cad55829` |

JetBrains Mono 2.304 carries the [SIL Open Font License](JetBrainsMono-OFL.txt).
The packages also include the [Nerd Fonts assembly license](Symbols-LICENSE.txt)
and [icon-set notices](Symbols-NOTICES.txt).

DirectWrite loads both faces from the executable into a private collection.
The bar uses the bundled family for default text and Symbols Nerd Font for
private-use icons, including when the user chooses a different text family.
Other text families resolve through Windows. Settings serves the same bytes
locally as `moon-bar.ttf` and `moon-symbols.ttf` for its preview and icon picker.
