---
name: look-at-a-change
description: Look at a change to FerrisPass the way a user will see it, in light and dark, both text sizes and both languages. Use after changing anything under src/ui, design, locales, news or assets, before calling the change done.
---

# Look at a change

The tests say whether a window works, not whether it looks right. For that, somebody has to look. The design gallery saves its pages as pictures, so you can do it without a screen.

## 1. Before the change

Save all pages before you change anything. This takes a few minutes:

```sh
rm -rf target/pictures
cargo run --example design_gallery -- --pictures target/pictures/before
```

If you are going to change colors, run the second line again with `light-contrast dark-contrast 13 en` at the end. Those pictures go into the same folder.

If you have already started, leave your changes where they are. Check out the commit you started from in a second folder with `git worktree add`, run the command there, and give it the full path of `target/pictures/before` in your first folder.

## 2. After the change

```sh
rm -rf target/pictures/after
cargo run --example design_gallery -- --pictures target/pictures/after
diff -rq target/pictures/before target/pictures/after
```

If you ran the second line twice before the change, do it here too, before you compare.

The same code draws the same picture, so `diff` names every page that looks different now. Look at each of them, including the ones you did not mean to change. If the page you changed is not on the list, the gallery does not show that state yet. Add it to the page.

While you are still working, draw only the page you are on: `settings dark 15 de`. [The section about pictures](../../../docs/how-it-works/interface.md#pages-as-pictures) explains the words.

## 3. What to look for

- Is any text cut off, or on top of something else? German at 15 points shows it first.
- Do edges, baselines and gaps line up with what is around them?
- Is there only one copper button in the view, and is it the main action?
- Does every color that means something have a word or a shape beside it?
- Can you read the secondary text and see the focus ring, in light and in dark?
- Do long names still fit? The page `main-window-hard-cases` has some.
- Does it look as if it had always been there? Compare it with a page you did not change.

[interface.md](../../../docs/how-it-works/interface.md) has the rules behind these questions.

## 4. The app itself

The gallery cannot show how one window leads to the next, or how the keyboard, VoiceOver and "Reduce motion" work. For that you need the app, and a person at the Mac who has agreed to it: the app comes to the front and takes the keyboard. If FerrisPass is already running, ask them to quit it. Do not stop it yourself.

```sh
home=$(mktemp -d)
cargo build --bin ferrispass
cargo run --example make_test_vault -- "$home/test.kdbx"
HOME=$home target/debug/ferrispass -AppleLanguages '(de)'
```

The third line asks for a master password, which the person makes up. With a home folder of its own, the app starts as if it had just been installed and knows none of their vaults. `(en)` starts it in English.

## 5. Say what you saw

Name the pages you checked, in which mode, text size and language, and what is different. Show the pictures from before and after side by side. Also say what you did not check.
