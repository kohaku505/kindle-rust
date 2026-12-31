slint::slint! {
    struct BookInfo {
        title: string,
        short_title: string,
        meta: string,
        path: string,
        cover: string,
        cover_image: image,
        has_cover: bool,
    }

    struct WifiNetInfo {
        ssid: string,
        detail: string,
        signal: int,
        connected: bool,
        saved: bool,
        secured: bool,
    }

    component StatusBar inherits Rectangle {
        in property <string> clock_text: "";
        in property <string> wifi_text: "";
        in property <string> battery_text: "";
        in property <bool> dark: false;
        height: 58px;
        background: transparent;
        Text {
            x: 30px;
            y: 0px;
            height: 58px;
            text: root.clock_text;
            font-size: 24px;
            font-weight: 700;
            color: root.dark ? #ffffff : #000000;
            vertical-alignment: center;
        }
        Text {
            x: 30px;
            y: 0px;
            width: parent.width - 60px;
            height: 58px;
            text: root.wifi_text + "    " + root.battery_text;
            font-size: 23px;
            font-weight: 700;
            color: root.dark ? #ffffff : #000000;
            horizontal-alignment: right;
            vertical-alignment: center;
        }
    }

    component OceanButton inherits Rectangle {
        in property <string> label;
        in property <bool> dark: false;
        in property <bool> filled: false;
        in property <length> text_size: 28px;
        in property <length> btn_height: 68px;
        callback clicked();
        horizontal-stretch: 1;
        vertical-stretch: 0;
        height: root.btn_height;
        border-width: 2px;
        border-radius: 10px;
        border-color: root.dark ? #ffffff : #000000;
        background: touch.pressed
            ? (root.dark ? #707070 : #b4b4b4)
            : root.filled
                ? (root.dark ? #ffffff : #000000)
                : (root.dark ? #000000 : #ffffff);
        Text {
            width: 100%;
            height: 100%;
            text: root.label;
            font-size: root.text_size;
            font-weight: 700;
            color: root.filled
                ? (root.dark ? #000000 : #ffffff)
                : (root.dark ? #ffffff : #000000);
            horizontal-alignment: center;
            vertical-alignment: center;
        }
        touch := TouchArea {
            clicked => { root.clicked(); }
        }
    }

    component PlainAction inherits Rectangle {
        in property <string> label;
        in property <bool> dark: false;
        in property <length> action_width: 120px;
        in property <length> text_size: 28px;
        in property <int> align: 1;
        callback clicked();
        width: root.action_width;
        height: 60px;
        border-radius: 8px;
        background: touch.pressed
            ? (root.dark ? #707070 : #d8d8d8)
            : transparent;
        Text {
            width: 100%;
            height: 100%;
            text: root.label;
            font-size: root.text_size;
            font-weight: 700;
            color: root.dark ? #ffffff : #000000;
            horizontal-alignment: root.align == 0 ? left : (root.align == 2 ? right : center);
            vertical-alignment: center;
        }
        touch := TouchArea {
            clicked => { root.clicked(); }
        }
    }

    component SignalBars inherits Rectangle {
        in property <int> level: 0;
        in property <bool> dark: false;
        width: 44px;
        height: 36px;
        background: transparent;
        Rectangle { x: 1px;  y: 26px; width: 6px; height: 10px; background: root.level >= 1 ? (root.dark ? #ffffff : #000000) : (root.dark ? #333333 : #c9c9c9); }
        Rectangle { x: 12px; y: 18px; width: 6px; height: 18px; background: root.level >= 2 ? (root.dark ? #ffffff : #000000) : (root.dark ? #333333 : #c9c9c9); }
        Rectangle { x: 23px; y: 10px; width: 6px; height: 26px; background: root.level >= 3 ? (root.dark ? #ffffff : #000000) : (root.dark ? #333333 : #c9c9c9); }
        Rectangle { x: 34px; y: 2px;  width: 6px; height: 34px; background: root.level >= 4 ? (root.dark ? #ffffff : #000000) : (root.dark ? #333333 : #c9c9c9); }
    }

    component SwitchPill inherits Rectangle {
        in property <bool> checked: false;
        in property <bool> dark: false;
        width: 92px;
        height: 48px;
        border-width: 2px;
        border-radius: 24px;
        border-color: root.dark ? #ffffff : #000000;
        background: root.checked ? (root.dark ? #ffffff : #000000) : (root.dark ? #000000 : #ffffff);
        Rectangle {
            x: root.checked ? parent.width - 40px : 6px;
            y: 5px;
            width: 34px;
            height: 34px;
            border-radius: 17px;
            background: root.checked ? (root.dark ? #000000 : #ffffff) : (root.dark ? #ffffff : #000000);
        }
    }

    component CoverCard inherits Rectangle {
        in property <BookInfo> info;
        in property <bool> dark: false;
        in property <bool> compact: false;
        in property <length> card_width: 308px;
        callback clicked();
        callback long-pressed();
        callback swipe-next();
        callback swipe-prev();
        property <bool> holding: false;
        property <bool> long_fired: false;
        width: root.card_width;
        height: root.compact ? 330px : 496px;
        horizontal-stretch: 0;
        vertical-stretch: 0;
        clip: true;
        background: transparent;

        VerticalLayout {
            spacing: 0px;
            alignment: start;
            Rectangle {
                height: root.compact ? 252px : 416px;
                width: 100%;
                border-width: 1px;
                border-radius: 4px;
                border-color: root.dark ? #ffffff : #000000;
                background: root.dark ? #000000 : #ffffff;
                clip: true;
                if root.info.has_cover : Image {
                    source: root.info.cover_image;
                    width: 100%;
                    height: 100%;
                    image-fit: contain;
                }
                if !root.info.has_cover : VerticalLayout {
                    padding-left: 18px;
                    padding-right: 18px;
                    spacing: 10px;
                    alignment: center;
                    Rectangle { height: 2px; background: root.dark ? #ffffff : #000000; }
                    Text {
                        text: root.info.cover;
                        font-size: root.compact ? 60px : 92px;
                        font-weight: 700;
                        color: root.dark ? #ffffff : #000000;
                        horizontal-alignment: center;
                    }
                    Rectangle { height: 2px; background: root.dark ? #ffffff : #000000; }
                    Text {
                        text: "KINDLE LIBRARY";
                        font-size: 19px;
                        color: root.dark ? #ffffff : #000000;
                        horizontal-alignment: center;
                    }
                }
            }
            Rectangle { height: root.compact ? 8px : 12px; background: transparent; }
            Text {
                text: root.info.short_title;
                font-size: root.compact ? 27px : 30px;
                font-weight: 700;
                color: root.dark ? #ffffff : #000000;
                horizontal-alignment: left;
                vertical-stretch: 0;
            }
            Text {
                text: root.info.meta;
                font-size: root.compact ? 20px : 22px;
                color: root.dark ? #cccccc : #333333;
                horizontal-alignment: left;
                vertical-stretch: 0;
            }
        }

        TouchArea {
            pointer-event(event) => {
                if (event.kind == PointerEventKind.down) {
                    root.holding = true;
                    root.long_fired = false;
                } else if (event.kind == PointerEventKind.up) {
                    let dx = self.mouse-x - self.pressed-x;
                    let dy = self.mouse-y - self.pressed-y;
                    let ax = dx < 0px ? -dx : dx;
                    let ay = dy < 0px ? -dy : dy;
                    if (root.holding && !root.long_fired && ax >= 84px && ax > ay * 1.15) {
                        if (dx < 0px) { root.swipe-next(); } else { root.swipe-prev(); }
                    } else if (root.holding && !root.long_fired && ay >= 84px && ay > ax * 1.15) {
                        if (dy < 0px) { root.swipe-next(); } else { root.swipe-prev(); }
                    } else if (root.holding && !root.long_fired) {
                        root.clicked();
                    }
                    root.holding = false;
                } else if (event.kind == PointerEventKind.cancel) {
                    root.holding = false;
                }
            }
        }
        Timer {
            interval: 650ms;
            running: root.holding && !root.long_fired;
            triggered => {
                root.holding = false;
                root.long_fired = true;
                root.long-pressed();
            }
        }
        if root.holding : Rectangle {
            x: 0; y: 0; width: 100%; height: 100%;
            background: root.dark ? #707070d9 : #b4b4b4d9;
        }
    }

    component ListBookRow inherits Rectangle {
        in property <BookInfo> info;
        in property <bool> dark: false;
        in property <bool> compact: false;
        callback clicked();
        callback long-pressed();
        callback swipe-next();
        callback swipe-prev();
        property <bool> holding: false;
        property <bool> long_fired: false;
        horizontal-stretch: 1;
        vertical-stretch: 0;
        height: root.compact ? 80px : 122px;
        border-width: 0px;
        background: root.holding
            ? (root.dark ? #707070 : #b4b4b4)
            : (root.dark ? #000000 : #ffffff);
        clip: true;
        Rectangle { y: parent.height - 2px; width: 100%; height: 2px; background: root.dark ? #888888 : #666666; }
        HorizontalLayout {
            x: 0;
            y: 0;
            width: parent.width;
            height: parent.height;
            padding-left: 16px;
            padding-right: 16px;
            padding-top: 10px;
            padding-bottom: 10px;
            spacing: 18px;
            // Cover thumbnail on the left, like the grid.
            Rectangle {
                width: root.compact ? 52px : 72px;
                height: root.compact ? 60px : 96px;
                border-width: 2px;
                border-radius: 4px;
                border-color: root.dark ? #888888 : #666666;
                background: root.dark ? #000000 : #ffffff;
                clip: true;
                if root.info.has_cover : Image {
                    source: root.info.cover_image;
                    width: 100%;
                    height: 100%;
                    image-fit: contain;
                }
                if !root.info.has_cover : Text {
                    text: root.info.cover;
                    font-size: root.compact ? 22px : 32px;
                    font-weight: 700;
                    color: root.dark ? #ffffff : #000000;
                    horizontal-alignment: center;
                    vertical-alignment: center;
                }
            }
            VerticalLayout {
                spacing: root.compact ? 6px : 8px;
                alignment: center;
                horizontal-stretch: 1;
                Text {
                    text: root.info.title;
                    font-size: root.compact ? 27px : 33px;
                    font-weight: 700;
                    color: root.dark ? #ffffff : #000000;
                    horizontal-alignment: left;
                }
                Text {
                    text: root.info.meta;
                    font-size: root.compact ? 19px : 23px;
                    color: root.dark ? #cccccc : #333333;
                    horizontal-alignment: left;
                }
            }
        }
        TouchArea {
            pointer-event(event) => {
                if (event.kind == PointerEventKind.down) {
                    root.holding = true;
                    root.long_fired = false;
                } else if (event.kind == PointerEventKind.up) {
                    let dx = self.mouse-x - self.pressed-x;
                    let dy = self.mouse-y - self.pressed-y;
                    let ax = dx < 0px ? -dx : dx;
                    let ay = dy < 0px ? -dy : dy;
                    if (root.holding && !root.long_fired && ax >= 84px && ax > ay * 1.15) {
                        if (dx < 0px) { root.swipe-next(); } else { root.swipe-prev(); }
                    } else if (root.holding && !root.long_fired && ay >= 84px && ay > ax * 1.15) {
                        if (dy < 0px) { root.swipe-next(); } else { root.swipe-prev(); }
                    } else if (root.holding && !root.long_fired) {
                        root.clicked();
                    }
                    root.holding = false;
                } else if (event.kind == PointerEventKind.cancel) {
                    root.holding = false;
                }
            }
        }
        Timer {
            interval: 650ms;
            running: root.holding && !root.long_fired;
            triggered => {
                root.holding = false;
                root.long_fired = true;
                root.long-pressed();
            }
        }
    }

    component MyRow inherits Rectangle {
        in property <string> label;
        in property <string> sub;
        in property <bool> dark: false;
        in property <bool> compact: false;
        in property <int> trailing: 1; // 0 none, 1 chevron, 2 switch
        in property <bool> checked: false;
        callback clicked();
        height: root.compact ? 90px : 128px;
        horizontal-stretch: 1;
        vertical-stretch: 0;
        background: touch.pressed ? (root.dark ? #707070 : #ececec) : transparent;
        Rectangle { y: parent.height - 2px; width: 100%; height: 2px; background: root.dark ? #888888 : #666666; }
        // Explicit geometry: nested layout alignment on e-ink produced visibly
        // off-centre switches/chevrons, so the row is positioned by measured boxes.
        Text {
            x: 12px;
            y: root.compact ? 8px : 18px;
            width: root.trailing == 0 ? parent.width - 24px : (root.trailing == 2 ? parent.width - 200px : parent.width - 84px);
            height: root.compact ? 40px : 52px;
            text: root.label;
            font-size: root.compact ? 30px : 37px;
            font-weight: 700;
            color: root.dark ? #ffffff : #000000;
            horizontal-alignment: left;
            vertical-alignment: center;
            overflow: elide;
        }
        Text {
            x: 12px;
            y: root.compact ? 50px : 76px;
            width: root.trailing == 0 ? parent.width - 24px : (root.trailing == 2 ? parent.width - 200px : parent.width - 84px);
            height: root.compact ? 30px : 34px;
            text: root.sub;
            font-size: root.compact ? 23px : 27px;
            color: root.dark ? #cccccc : #333333;
            horizontal-alignment: left;
            vertical-alignment: center;
            overflow: elide;
        }
        if root.trailing == 1 : Text {
            x: parent.width - (root.compact ? 56px : 72px);
            y: 0px;
            width: root.compact ? 36px : 44px;
            height: parent.height;
            text: "›";
            font-size: root.compact ? 44px : 56px;
            font-weight: 700;
            color: root.dark ? #ffffff : #000000;
            horizontal-alignment: center;
            vertical-alignment: center;
        }
        if root.trailing == 2 : Text {
            x: parent.width - (root.compact ? 172px : 188px);
            y: 0px;
            width: root.compact ? 56px : 72px;
            height: parent.height;
            text: root.checked ? "开" : "关";
            font-size: root.compact ? 24px : 28px;
            font-weight: 700;
            color: root.dark ? #cccccc : #222222;
            horizontal-alignment: right;
            vertical-alignment: center;
        }
        if root.trailing == 2 : SwitchPill {
            x: parent.width - 104px;
            y: root.compact ? 21px : 40px;
            checked: root.checked;
            dark: root.dark;
        }
        touch := TouchArea { clicked => { root.clicked(); } }
    }

    component WifiRow inherits Rectangle {
        in property <WifiNetInfo> info;
        in property <bool> dark: false;
        callback clicked();
        height: 104px;
        horizontal-stretch: 1;
        vertical-stretch: 0;
        background: touch.pressed ? (root.dark ? #707070 : #ececec) : transparent;
        Rectangle { y: parent.height - 2px; width: 100%; height: 2px; background: root.dark ? #888888 : #666666; }
        Text {
            x: 8px;
            y: 16px;
            width: parent.width - 190px;
            height: 48px;
            text: (root.info.connected ? "● " : "") + root.info.ssid;
            font-size: 33px;
            font-weight: 700;
            color: root.dark ? #ffffff : #000000;
            horizontal-alignment: left;
            vertical-alignment: center;
            overflow: elide;
        }
        Text {
            x: 8px;
            y: 66px;
            width: parent.width - 190px;
            height: 32px;
            text: root.info.detail;
            font-size: 24px;
            color: root.dark ? #cccccc : #333333;
            horizontal-alignment: left;
            vertical-alignment: center;
            overflow: elide;
        }
        // Bars are 44x36, row is 104 high: y = (104 - 36) / 2 = 34.
        SignalBars { x: parent.width - 128px; y: 34px; level: root.info.signal; dark: root.dark; }
        Text {
            x: parent.width - 62px;
            y: 0px;
            width: 48px;
            height: 104px;
            text: "›";
            font-size: 50px;
            font-weight: 700;
            color: root.dark ? #ffffff : #000000;
            horizontal-alignment: center;
            vertical-alignment: center;
        }
        touch := TouchArea { clicked => { root.clicked(); } }
    }

    component KeyButton inherits Rectangle {
        in property <string> label;
        in property <bool> dark: false;
        in property <bool> filled: false;
        in property <length> key_width: 92px;
        in property <length> key_text: 38px;
        callback clicked();
        width: root.key_width;
        height: 86px;
        border-width: 2px;
        border-radius: 9px;
        border-color: root.dark ? #ffffff : #000000;
        background: touch.pressed
            ? (root.dark ? #707070 : #b4b4b4)
            : root.filled
                ? (root.dark ? #ffffff : #000000)
                : (root.dark ? #000000 : #ffffff);
        Text {
            width: 100%;
            height: 100%;
            text: root.label;
            font-size: root.key_text;
            font-weight: root.filled ? 700 : 400;
            color: root.filled
                ? (root.dark ? #000000 : #ffffff)
                : (root.dark ? #ffffff : #000000);
            horizontal-alignment: center;
            vertical-alignment: center;
        }
        touch := TouchArea { clicked => { root.clicked(); } }
    }

    component ShelfSleepScreen inherits Rectangle {
        in property <string> clock_text: "--:--";
        in property <string> battery_text: "电量 -- · 状态未知";
        callback wake();
        width: 100%;
        height: 100%;
        background: #000000;

        // The original neon artwork is a fixed 1072x1448 portrait composition.
        // Keep it pixel-identical in portrait and proportionally scale the whole
        // canvas into the 1448x1072 landscape panel, centered with black rails.
        Rectangle {
            x: root.width > root.height ? 327.1823px : 0px;
            y: 0px;
            width: 1072px;
            height: 1448px;
            background: #050608;
            transform-origin: { x: 0px, y: 0px };
            transform-scale: root.width > root.height ? 0.74033149 : 1.0;

        // Outer HUD rail with deliberately broken/offset segments.
        Rectangle {
            x: 30px;
            y: 30px;
            width: parent.width - 60px;
            height: parent.height - 60px;
            background: transparent;
            border-width: 3px;
            border-color: #6fd6e3;
        }
        Rectangle { x: 30px; y: 30px; width: 174px; height: 11px; background: #ff4fd8; }
        Rectangle { x: 214px; y: 30px; width: 54px; height: 11px; background: #a9f7ff; }
        Rectangle { x: 286px; y: 30px; width: 18px; height: 11px; background: #a9f7ff; }
        Rectangle { x: 1019px; y: 30px; width: 22px; height: 156px; background: #ff4fd8; }
        Rectangle { x: 1019px; y: 198px; width: 22px; height: 44px; background: #a9f7ff; }
        Rectangle { x: 30px; y: 1343px; width: 22px; height: 74px; background: #ff4fd8; }
        Rectangle { x: 30px; y: 1406px; width: 22px; height: 11px; background: #a9f7ff; }
        Rectangle { x: 606px; y: 1406px; width: 92px; height: 11px; background: #ff4fd8; }
        Rectangle { x: 708px; y: 1406px; width: 258px; height: 11px; background: #a9f7ff; }
        Rectangle { x: 1019px; y: 1288px; width: 22px; height: 70px; background: #a9f7ff; }

        // Top telemetry strip.
        Rectangle { x: 76px; y: 74px; width: 16px; height: 16px; background: #a9f7ff; }
        Rectangle { x: 98px; y: 74px; width: 6px; height: 16px; background: #ff4fd8; }
        Text {
            x: 122px;
            y: 63px;
            text: "KINDLE // RUST";
            font-size: 27px;
            font-weight: 700;
            letter-spacing: 4px;
            color: #a9f7ff;
        }
        Text {
            x: 604px;
            y: 64px;
            width: 390px;
            text: "STANDBY MODE";
            font-size: 24px;
            font-weight: 700;
            letter-spacing: 3px;
            color: #ff6ad9;
            horizontal-alignment: right;
        }
        Rectangle { x: 76px; y: 112px; width: 918px; height: 2px; background: #24434b; }
        Rectangle { x: 76px; y: 110px; width: 172px; height: 6px; background: #ff4fd8; }
        Rectangle { x: 256px; y: 110px; width: 72px; height: 6px; background: #a9f7ff; }
        Rectangle { x: 958px; y: 110px; width: 36px; height: 6px; background: #a9f7ff; }

        // Small system kicker and a circuit-like side label.
        Text {
            x: 78px;
            y: 202px;
            text: "PURE RUST ENGINE  //  E-INK TERMINAL";
            font-size: 24px;
            font-weight: 700;
            letter-spacing: 2px;
            color: #ff6ad9;
        }
        Rectangle { x: 920px; y: 208px; width: 28px; height: 28px; background: #a9f7ff; }
        Rectangle { x: 956px; y: 208px; width: 12px; height: 28px; background: #ff4fd8; }
        Rectangle { x: 976px; y: 208px; width: 18px; height: 28px; background: #37545c; }

        // Oversized mixed-case wordmarks with offset magenta "glitch" copies.
        // The lowercase "kindle" and capitalised "Rust" are both explicit here.
        Text {
            x: 86px;
            y: 332px;
            text: "kindle";
            font-size: 160px;
            font-weight: 700;
            color: #d742bb;
        }
        Text {
            x: 76px;
            y: 324px;
            text: "kindle";
            font-size: 160px;
            font-weight: 700;
            color: #d7fbff;
        }
        Text {
            x: 88px;
            y: 524px;
            text: "Rust";
            font-size: 212px;
            font-weight: 700;
            color: #d742bb;
        }
        Text {
            x: 76px;
            y: 514px;
            text: "Rust";
            font-size: 212px;
            font-weight: 700;
            color: #f4fdff;
        }
        Rectangle { x: 538px; y: 546px; width: 42px; height: 160px; background: #a9f7ff; }
        Rectangle { x: 588px; y: 546px; width: 12px; height: 160px; background: #ff4fd8; }

        // Right-side signal columns; varied heights make a digital skyline.
        Rectangle { x: 808px; y: 404px; width: 30px; height: 92px; background: #263f47; }
        Rectangle { x: 846px; y: 364px; width: 30px; height: 132px; background: #4a8997; }
        Rectangle { x: 884px; y: 326px; width: 30px; height: 170px; background: #a9f7ff; }
        Rectangle { x: 922px; y: 382px; width: 30px; height: 114px; background: #d75cc1; }
        Rectangle { x: 960px; y: 420px; width: 30px; height: 76px; background: #37545c; }
        Rectangle { x: 808px; y: 510px; width: 182px; height: 2px; background: #37545c; }
        Text {
            x: 808px;
            y: 526px;
            width: 186px;
            text: "SIGNAL/SLEEP";
            font-size: 19px;
            font-weight: 700;
            letter-spacing: 1px;
            color: #7cced9;
            horizontal-alignment: right;
        }
        Rectangle { x: 808px; y: 568px; width: 182px; height: 2px; background: #37545c; }
        Rectangle { x: 808px; y: 588px; width: 126px; height: 8px; background: #a9f7ff; }
        Rectangle { x: 942px; y: 588px; width: 48px; height: 8px; background: #d75cc1; }
        Rectangle { x: 808px; y: 612px; width: 62px; height: 4px; background: #37545c; }
        Rectangle { x: 878px; y: 612px; width: 112px; height: 4px; background: #263f47; }

        // Broken underline / glitch fragments below the wordmarks.
        Rectangle { x: 76px; y: 760px; width: 272px; height: 8px; background: #ff4fd8; }
        Rectangle { x: 358px; y: 760px; width: 144px; height: 8px; background: #a9f7ff; }
        Rectangle { x: 512px; y: 760px; width: 52px; height: 8px; background: #37545c; }
        Text {
            x: 78px;
            y: 796px;
            text: "NEON SHELF  /  SILENT MODE  /  NO SIGNAL REQUIRED";
            font-size: 25px;
            font-weight: 700;
            letter-spacing: 2px;
            color: #8fe8f2;
        }

        // Standby instrument panel: live clock + power telemetry.
        Rectangle {
            x: 76px;
            y: 878px;
            width: 918px;
            height: 218px;
            background: #091014;
            border-width: 2px;
            border-color: #31545d;
        }
        Rectangle { x: 76px; y: 878px; width: 12px; height: 218px; background: #ff4fd8; }
        Rectangle { x: 88px; y: 878px; width: 56px; height: 6px; background: #a9f7ff; }
        Text {
            x: 110px;
            y: 902px;
            text: "LOCAL TIME // 24H";
            font-size: 22px;
            font-weight: 700;
            letter-spacing: 2px;
            color: #7cced9;
        }
        Text {
            x: 106px;
            y: 933px;
            text: root.clock_text;
            font-size: 108px;
            font-weight: 700;
            letter-spacing: 3px;
            color: #eefdff;
        }
        Rectangle { x: 512px; y: 910px; width: 2px; height: 152px; background: #31545d; }
        Rectangle { x: 524px; y: 910px; width: 8px; height: 42px; background: #a9f7ff; }
        Text {
            x: 554px;
            y: 902px;
            text: "POWER STATUS // OASIS";
            font-size: 22px;
            font-weight: 700;
            letter-spacing: 2px;
            color: #ff6ad9;
        }
        Text {
            x: 550px;
            y: 966px;
            width: 420px;
            text: root.battery_text;
            font-size: 34px;
            font-weight: 700;
            color: #d7fbff;
        }
        Rectangle { x: 550px; y: 1028px; width: 300px; height: 6px; background: #37545c; }
        Rectangle { x: 550px; y: 1028px; width: 138px; height: 6px; background: #a9f7ff; }
        Rectangle { x: 696px; y: 1028px; width: 38px; height: 6px; background: #ff4fd8; }
        Rectangle { x: 862px; y: 962px; width: 20px; height: 92px; background: #31545d; }
        Rectangle { x: 892px; y: 982px; width: 20px; height: 72px; background: #a9f7ff; }
        Rectangle { x: 922px; y: 972px; width: 20px; height: 82px; background: #ff4fd8; }

        // Lower scanline tail and wake instruction.
        Rectangle { x: 76px; y: 1130px; width: 918px; height: 2px; background: #24434b; }
        Rectangle { x: 76px; y: 1130px; width: 74px; height: 10px; background: #a9f7ff; }
        Rectangle { x: 160px; y: 1130px; width: 32px; height: 10px; background: #ff4fd8; }
        Rectangle { x: 202px; y: 1130px; width: 10px; height: 10px; background: #a9f7ff; }
        Rectangle { x: 864px; y: 1130px; width: 130px; height: 10px; background: #24434b; }
        Rectangle { x: 872px; y: 1136px; width: 40px; height: 4px; background: #a9f7ff; }
        Rectangle { x: 76px; y: 1168px; width: 918px; height: 156px; background: #060b0e; border-width: 2px; border-color: #1f3840; }
        Rectangle { x: 92px; y: 1184px; width: 28px; height: 28px; background: #ff4fd8; }
        Rectangle { x: 128px; y: 1184px; width: 8px; height: 28px; background: #a9f7ff; }
        Text {
            x: 100px;
            y: 1228px;
            width: 870px;
            text: "按电源键  //  唤醒书架";
            font-size: 39px;
            font-weight: 700;
            letter-spacing: 4px;
            color: #f4fdff;
            horizontal-alignment: left;
        }
        Text {
            x: 104px;
            y: 1284px;
            text: "PRESS POWER TO RESUME   /   KINDLE + RUST";
            font-size: 21px;
            font-weight: 700;
            letter-spacing: 3px;
            color: #7cced9;
        }
        Rectangle { x: 976px; y: 1178px; width: 28px; height: 132px; background: #10262d; }
        Rectangle { x: 984px; y: 1190px; width: 12px; height: 84px; background: #a9f7ff; }
        Rectangle { x: 984px; y: 1282px; width: 12px; height: 16px; background: #ff4fd8; }

        // Footer rail inside the custom sleep frame.
        Rectangle { x: 76px; y: 1360px; width: 918px; height: 2px; background: #24434b; }
        Text {
            x: 78px;
            y: 1374px;
            text: "SHELF.SLEEP  /  RUST CORE ONLINE  /  DISPLAY HOLD";
            font-size: 19px;
            font-weight: 700;
            letter-spacing: 2px;
            color: #5f9ba7;
        }
        Text {
            x: 760px;
            y: 1374px;
            width: 224px;
            text: "NODE 01 // IDLE";
            font-size: 19px;
            font-weight: 700;
            letter-spacing: 2px;
            color: #d75cc1;
            horizontal-alignment: right;
        }

        // Consume touch while sleeping. Only the hardware power key wakes.
        TouchArea {
            clicked => { }
        }
        }
    }

    export component AppWindow inherits Window {
        in-out property <bool> night: false;
        in-out property <bool> grid_view: true;
        in-out property <bool> send_running: false;
        in-out property <string> send_status: "WiFi 传书：已停止";
        in-out property <string> battery_text: "电量 -- · 状态未知";
        in-out property <string> clock_text: "--:--";
        in-out property <string> brightness_text: "阅读灯 --";
        in-out property <int> brightness_level: 0;
        in-out property <int> brightness_max: 24;
        in-out property <float> brightness_fraction: 0.0;
        in-out property <bool> sleep_mode: false;
        in-out property <[BookInfo]> books;
        in-out property <int> total_books: 0;
        in-out property <int> page: 1;
        in-out property <int> page_count: 1;
        in-out property <int> grid_cols: root.width > root.height ? 4 : 3;
        in-out property <bool> allow_landscape: false;
        in-out property <int> dialog_stage: 0;
        in-out property <string> menu_title: "";
        in-out property <string> menu_path: "";

        in-out property <int> active_tab: 0;
        in-out property <int> subpage: 0; // 0 main, 1 wifi, 2 pagekeys

        in-out property <string> wifi_bar_text: "WiFi 关";
        in-out property <bool> wifi_enabled: false;
        in-out property <bool> wifi_connected: false;
        in-out property <bool> wifi_busy: false;
        in-out property <string> wifi_state_label: "WiFi 已关闭";
        in-out property <string> wifi_ssid: "";
        in-out property <string> wifi_detail: "打开右上角开关后可扫描附近网络";
        in-out property <string> wifi_scan_meta: "尚未扫描";
        in-out property <[WifiNetInfo]> wifi_networks;
        in-out property <string> wifi_notice: "";
        in-out property <bool> wifi_password_open: false;
        in-out property <string> wifi_selected_ssid: "";
        in-out property <bool> wifi_password_visible: false;
        in-out property <string> wifi_password_plain: "";
        in-out property <string> wifi_password_mask: "";
        in-out property <int> wifi_password_count: 0;
        in-out property <bool> wifi_key_shift: false;
        in-out property <bool> wifi_symbol_page: false;
        in-out property <bool> wifi_selected_secured: true;

        in-out property <int> pk_mode_0: 0;
        in-out property <int> pk_mode_1: 0;
        in-out property <int> pk_mode_2: 0;
        in-out property <int> pk_mode_3: 0;
        in-out property <string> pk_detail_0: "键 A 下一页 · 键 B 上一页";
        in-out property <string> pk_detail_1: "键 A 上一页 · 键 B 下一页";
        in-out property <string> pk_detail_2: "键 A 上一页 · 键 B 下一页";
        in-out property <string> pk_detail_3: "键 A 下一页 · 键 B 上一页";
        in-out property <bool> shelf_pagekeys: true;

        in-out property <length> cover_width: root.width > root.height ? 320px : 308px;

        callback toggle-night();
        callback toggle-view();
        callback toggle-send();
        callback refresh-library();
        callback prev-page();
        callback next-page();
        callback open-book(path: string);
        callback delete-book(path: string);
        callback reboot-rust();
        callback usb-handoff();
        callback exit-app();
        callback user-activity();
        callback wake-from-sleep();
        callback brightness-step(delta: int);
        callback brightness-preset(percent: int);
        callback toggle-landscape-rotation();

        callback wifi-toggle-enabled();
        callback wifi-scan();
        callback wifi-disconnect();
        callback wifi-network-clicked(ssid: string);
        callback wifi-forget(ssid: string);
        callback wifi-password-key(text: string);
        callback wifi-password-backspace();
        callback wifi-password-close();
        callback wifi-password-connect();
        callback wifi-password-toggle-visible();

        callback set-pagekey-mode(rotation: int, mode: int);
        callback toggle-shelf-pagekeys();

        background: root.night ? #000000 : #ffffff;

        // Root backdrop: resets shelf idle timer when inactive space is touched.
        TouchArea {
            pointer-event(event) => {
                if (event.kind == PointerEventKind.down) { root.user-activity(); }
            }
        }

        if root.subpage == 0 : Rectangle {
            x: 0; y: 0; width: 100%; height: 100%; background: transparent;
            if root.active_tab == 0 : VerticalLayout {
                padding: 0px;
                spacing: 0px;
                StatusBar {
                    clock_text: root.clock_text;
                    wifi_text: root.wifi_bar_text;
                    battery_text: root.battery_text;
                    dark: root.night;
                    vertical-stretch: 0;
                }
                // Header: title + view segmented + refresh.
                Rectangle {
                    height: 112px;
                    width: 100%;
                    vertical-stretch: 0;
                    background: transparent;
                    Text {
                        x: 48px; y: 0px; height: 112px;
                        text: "书架";
                        font-size: 64px; font-weight: 700; letter-spacing: 2px;
                        color: root.night ? #ffffff : #000000;
                        vertical-alignment: center;
                    }
                    Rectangle {
                        x: parent.width - 48px - 430px;
                        y: 24px;
                        width: 222px; height: 64px;
                        border-width: 2px; border-radius: 10px; border-color: root.night ? #ffffff : #000000;
                        background: transparent;
                        Rectangle {
                            x: 0px; y: 0px; width: 111px; height: 60px;
                            background: root.grid_view ? (root.night ? #ffffff : #000000) : transparent;
                            Text { width: 100%; height: 100%; text: "宫格"; font-size: 27px; font-weight: 700; color: root.grid_view ? (root.night ? #000000 : #ffffff) : (root.night ? #ffffff : #000000); horizontal-alignment: center; vertical-alignment: center; }
                            TouchArea { clicked => { root.user-activity(); if !root.grid_view { root.toggle-view(); } } }
                        }
                        Rectangle {
                            x: 113px; y: 0px; width: 107px; height: 60px;
                            background: !root.grid_view ? (root.night ? #ffffff : #000000) : transparent;
                            Text { width: 100%; height: 100%; text: "列表"; font-size: 27px; font-weight: 700; color: !root.grid_view ? (root.night ? #000000 : #ffffff) : (root.night ? #ffffff : #000000); horizontal-alignment: center; vertical-alignment: center; }
                            TouchArea { clicked => { root.user-activity(); if root.grid_view { root.toggle-view(); } } }
                        }
                    }
                    OceanButton {
                        x: parent.width - 48px - 104px;
                        y: 24px;
                        width: 104px;
                        height: 64px;
                        label: "刷新";
                        dark: root.night;
                        text_size: 28px;
                        btn_height: 64px;
                        clicked => { root.user-activity(); root.refresh-library(); }
                    }
                }

                // Books area (grid or list).
                if root.grid_view : Rectangle {
                    height: root.height - 58px - 112px - 58px - 104px;
                    width: 100%;
                    vertical-stretch: 0;
                    background: transparent;
                    clip: true;
                    TouchArea {
                        x: 0; y: 0; width: 100%; height: 100%;
                        pointer-event(event) => {
                            if (event.kind == PointerEventKind.down) { root.user-activity(); }
                            else if (event.kind == PointerEventKind.up) {
                                let dx = self.mouse-x - self.pressed-x;
                                let dy = self.mouse-y - self.pressed-y;
                                let ax = dx < 0px ? -dx : dx;
                                let ay = dy < 0px ? -dy : dy;
                                if (ax >= 84px && ax > ay * 1.15) {
                                    if (dx < 0px) { root.next-page(); } else { root.prev-page(); }
                                } else if (ay >= 84px && ay > ax * 1.15) {
                                    if (dy < 0px) { root.next-page(); } else { root.prev-page(); }
                                }
                            }
                        }
                    }
                    GridLayout {
                        x: 48px;
                        y: 18px;
                        spacing: root.width > root.height ? 24px : 26px;
                        for item[idx] in root.books : CoverCard {
                            row: idx / root.grid_cols;
                            col: Math.mod(idx, root.grid_cols);
                            info: item;
                            dark: root.night;
                            compact: root.width > root.height;
                            card_width: root.cover_width;
                            clicked => { root.open-book(item.path); }
                            long-pressed => {
                                root.menu_title = item.title;
                                root.menu_path = item.path;
                                root.dialog_stage = 1;
                            }
                            swipe-next => { root.next-page(); }
                            swipe-prev => { root.prev-page(); }
                        }
                    }
                }
                if !root.grid_view : Rectangle {
                    height: root.height - 58px - 112px - 58px - 104px;
                    width: 100%;
                    vertical-stretch: 0;
                    background: transparent;
                    clip: true;
                    TouchArea {
                        x: 0; y: 0; width: 100%; height: 100%;
                        pointer-event(event) => {
                            if (event.kind == PointerEventKind.down) { root.user-activity(); }
                            else if (event.kind == PointerEventKind.up) {
                                let dx = self.mouse-x - self.pressed-x;
                                let dy = self.mouse-y - self.pressed-y;
                                let ax = dx < 0px ? -dx : dx;
                                let ay = dy < 0px ? -dy : dy;
                                if (ax >= 84px && ax > ay * 1.15) {
                                    if (dx < 0px) { root.next-page(); } else { root.prev-page(); }
                                } else if (ay >= 84px && ay > ax * 1.15) {
                                    if (dy < 0px) { root.next-page(); } else { root.prev-page(); }
                                }
                            }
                        }
                    }
                    VerticalLayout {
                        x: 40px;
                        y: 12px;
                        width: parent.width - 80px;
                        spacing: 0px;
                        alignment: start;
                        for item in root.books : ListBookRow {
                            info: item;
                            dark: root.night;
                            compact: root.width > root.height;
                            clicked => { root.open-book(item.path); }
                            long-pressed => {
                                root.menu_title = item.title;
                                root.menu_path = item.path;
                                root.dialog_stage = 1;
                            }
                            swipe-next => { root.next-page(); }
                            swipe-prev => { root.prev-page(); }
                        }
                    }
                }

                // Slim pager row.
                Rectangle {
                    height: 58px;
                    width: 100%;
                    vertical-stretch: 0;
                    background: transparent;
                    HorizontalLayout {
                        x: 42px;
                        y: 0px;
                        width: parent.width - 84px;
                        height: 58px;
                        spacing: 12px;
                        alignment: center;
                        PlainAction {
                            label: "‹ 上一页";
                            dark: root.night;
                            action_width: 156px;
                            text_size: 27px;
                            align: 1;
                            clicked => { root.user-activity(); root.prev-page(); }
                        }
                        Rectangle { horizontal-stretch: 1; height: 1px; background: transparent; }
                        Text {
                            text: "第 " + root.page + " / " + root.page_count + " 页 · 共 " + root.total_books + " 本";
                            font-size: 24px;
                            color: root.night ? #cccccc : #444444;
                            horizontal-alignment: center;
                            vertical-alignment: center;
                        }
                        Rectangle { horizontal-stretch: 1; height: 1px; background: transparent; }
                        PlainAction {
                            label: "下一页 ›";
                            dark: root.night;
                            action_width: 156px;
                            text_size: 27px;
                            align: 1;
                            clicked => { root.user-activity(); root.next-page(); }
                        }
                    }
                }

                // Bottom navigation: only 书架 / 我的.
                Rectangle {
                    height: 104px;
                    width: 100%;
                    vertical-stretch: 0;
                    background: root.night ? #000000 : #ffffff;
                    border-width: 0px;
                    Rectangle { x: 0px; y: 0px; width: 100%; height: 2px; background: root.night ? #ffffff : #000000; }
                    Rectangle {
                        x: 0px; y: 0px; width: 50%; height: 102px;
                        background: nav_shelf_a.pressed ? (root.night ? #707070 : #ececec) : transparent;
                        Rectangle { x: (parent.width - 76px) / 2; y: -2px; width: 76px; height: 5px; background: root.night ? #ffffff : #000000; }
                        Text { width: 100%; y: 0px; height: 102px; text: "书架"; font-size: 30px; font-weight: 700; color: root.night ? #ffffff : #000000; horizontal-alignment: center; vertical-alignment: center; }
                        nav_shelf_a := TouchArea { clicked => { root.user-activity(); root.active_tab = 0; } }
                    }
                    Rectangle {
                        x: parent.width / 2; y: 0px; width: 50%; height: 102px;
                        background: nav_my_a.pressed ? (root.night ? #707070 : #ececec) : transparent;
                        Text { width: 100%; y: 0px; height: 102px; text: "我的"; font-size: 30px; font-weight: 700; color: root.night ? #ffffff : #444444; horizontal-alignment: center; vertical-alignment: center; }
                        nav_my_a := TouchArea { clicked => { root.user-activity(); root.active_tab = 1; } }
                    }
                }
            }

            if root.active_tab == 1 : VerticalLayout {
                padding: 0px;
                spacing: 0px;
                StatusBar {
                    clock_text: root.clock_text;
                    wifi_text: root.wifi_bar_text;
                    battery_text: root.battery_text;
                    dark: root.night;
                    vertical-stretch: 0;
                }
                Rectangle {
                    height: 112px;
                    width: 100%;
                    vertical-stretch: 0;
                    background: transparent;
                    Text { x: 48px; y: 0px; height: 112px; text: "我的"; font-size: 64px; font-weight: 700; letter-spacing: 2px; color: root.night ? #ffffff : #000000; vertical-alignment: center; }
                }
                Rectangle {
                    width: 100%;
                    vertical-stretch: 1;
                    background: transparent;
                    VerticalLayout {
                        x: 40px;
                        y: 0px;
                        width: parent.width - 80px;
                        spacing: 0px;
                        alignment: start;
                        Text { text: "网络与传书"; font-size: root.width > root.height ? 24px : 28px; color: root.night ? #cccccc : #333333; padding-left: 12px; padding-top: root.width > root.height ? 10px : 16px; padding-bottom: root.width > root.height ? 4px : 8px; }
                        Rectangle { width: 100%; height: 2px; background: root.night ? #ffffff : #000000; vertical-stretch: 0; }
                        MyRow { compact: root.width > root.height;
                            label: "WiFi · " + root.wifi_state_label;
                            sub: root.wifi_connected ? (root.wifi_ssid + " · " + root.wifi_detail) : root.wifi_detail;
                            dark: root.night;
                            trailing: 1;
                            clicked => { root.user-activity(); root.subpage = 1; }
                        }
                        MyRow { compact: root.width > root.height;
                            label: "WiFi 传书";
                            sub: root.send_status;
                            dark: root.night;
                            trailing: 1;
                            clicked => { root.user-activity(); root.dialog_stage = 7; }
                        }
                        MyRow { compact: root.width > root.height;
                            label: "USB 传书";
                            sub: "先点此项，看到原厂界面后再插入 USB 线";
                            dark: root.night;
                            trailing: 1;
                            clicked => { root.user-activity(); root.usb-handoff(); }
                        }
                        Text { text: "显示与阅读"; font-size: root.width > root.height ? 24px : 28px; color: root.night ? #cccccc : #333333; padding-left: 12px; padding-top: root.width > root.height ? 10px : 16px; padding-bottom: root.width > root.height ? 4px : 8px; }
                        Rectangle { width: 100%; height: 2px; background: root.night ? #ffffff : #000000; vertical-stretch: 0; }
                        MyRow { compact: root.width > root.height;
                            label: "亮度与显示";
                            sub: (root.night ? "夜间" : "日间") + " · " + root.brightness_text + "（" + Math.round(root.brightness_fraction * 100) + "%）";
                            dark: root.night;
                            trailing: 1;
                            clicked => { root.user-activity(); root.dialog_stage = 6; }
                        }
                        MyRow { compact: root.width > root.height;
                            label: "允许横屏旋转";
                            sub: "关闭：仅竖屏正反向；开启：允许横屏";
                            dark: root.night;
                            trailing: 2;
                            checked: root.allow_landscape;
                            clicked => { root.toggle-landscape-rotation(); }
                        }
                        MyRow { compact: root.width > root.height;
                            label: "实体翻页键";
                            sub: "按四个屏幕方向分别设置";
                            dark: root.night;
                            trailing: 1;
                            clicked => { root.user-activity(); root.subpage = 2; }
                        }
                        Text { text: "系统"; font-size: root.width > root.height ? 24px : 28px; color: root.night ? #cccccc : #333333; padding-left: 12px; padding-top: root.width > root.height ? 10px : 16px; padding-bottom: root.width > root.height ? 4px : 8px; }
                        Rectangle { width: 100%; height: 2px; background: root.night ? #ffffff : #000000; vertical-stretch: 0; }
                        MyRow { compact: root.width > root.height;
                            label: "重启";
                            sub: "重启 Rust 书架，或回到原厂系统";
                            dark: root.night;
                            trailing: 1;
                            clicked => { root.user-activity(); root.dialog_stage = 3; }
                        }
                    }
                    if root.width <= root.height : Text {
                        x: 0px;
                        y: parent.height - 66px;
                        width: 100%;
                        height: 40px;
                        text: "Kindle Oasis · Rust + Slint · 共 " + root.total_books + " 本";
                        font-size: 22px;
                        color: root.night ? #bbbbbb : #444444;
                        horizontal-alignment: center;
                        vertical-alignment: center;
                    }
                }
                Rectangle {
                    height: 104px;
                    width: 100%;
                    vertical-stretch: 0;
                    background: root.night ? #000000 : #ffffff;
                    Rectangle { x: 0px; y: 0px; width: 100%; height: 2px; background: root.night ? #ffffff : #000000; }
                    Rectangle {
                        x: 0px; y: 0px; width: 50%; height: 102px;
                        background: nav_shelf_b.pressed ? (root.night ? #707070 : #ececec) : transparent;
                        Text { width: 100%; y: 0px; height: 102px; text: "书架"; font-size: 30px; font-weight: 700; color: root.night ? #ffffff : #444444; horizontal-alignment: center; vertical-alignment: center; }
                        nav_shelf_b := TouchArea { clicked => { root.user-activity(); root.active_tab = 0; } }
                    }
                    Rectangle {
                        x: parent.width / 2; y: 0px; width: 50%; height: 102px;
                        background: nav_my_b.pressed ? (root.night ? #707070 : #ececec) : transparent;
                        Rectangle { x: (parent.width - 76px) / 2; y: -2px; width: 76px; height: 5px; background: root.night ? #ffffff : #000000; }
                        Text { width: 100%; y: 0px; height: 102px; text: "我的"; font-size: 30px; font-weight: 700; color: root.night ? #ffffff : #000000; horizontal-alignment: center; vertical-alignment: center; }
                        nav_my_b := TouchArea { clicked => { root.user-activity(); root.active_tab = 1; } }
                    }
                }
            }
        }

        // ================= WiFi sub page =================
        if root.subpage == 1 : Rectangle {
            x: 0; y: 0; width: 100%; height: 100%; background: root.night ? #000000 : #ffffff;
            Rectangle {
                x: 0px; y: 0px; width: 100%; height: 112px;
                background: root.night ? #000000 : #ffffff;
                border-width: 0px;
                Rectangle { x: 0px; y: 110px; width: 100%; height: 2px; background: root.night ? #ffffff : #000000; }
                PlainAction {
                    x: 28px; y: 21px; action_width: 112px; height: 68px;
                    label: "返回"; dark: root.night; text_size: 40px; align: 1;
                    clicked => { root.user-activity(); root.subpage = 0; }
                }
                Text { x: 180px; y: 0px; height: 110px; text: "WiFi"; font-size: 46px; font-weight: 700; color: root.night ? #ffffff : #000000; vertical-alignment: center; }
                Rectangle {
                    // Whole 开/关 + switch cluster is one 202x82 touch target so
                    // the label is tappable too, with a visible pressed state.
                    x: parent.width - 232px; y: 14px; width: 202px; height: 82px;
                    border-radius: 14px;
                    background: touch_wifi_switch.pressed ? (root.night ? #444444 : #d8d8d8) : transparent;
                    Text { x: 0px; y: 0px; width: 86px; height: 82px; text: root.wifi_enabled ? "开" : "关"; font-size: 27px; font-weight: 700; color: root.night ? #cccccc : #333333; horizontal-alignment: right; vertical-alignment: center; }
                    SwitchPill { x: 110px; y: 17px; checked: root.wifi_enabled; dark: root.night; }
                    touch_wifi_switch := TouchArea { clicked => { root.wifi-toggle-enabled(); } }
                }
            }
            // Hero: current connection.
            Rectangle {
                x: 44px; y: 112px; width: parent.width - 88px; height: 156px;
                background: transparent;
                Rectangle { x: 8px; y: 153px; width: 100%; height: 2px; background: root.night ? #ffffff : #000000; }
                Text { x: 8px; y: 26px; text: root.wifi_state_label; font-size: 26px; color: root.night ? #cccccc : #333333; }
                Text { x: 8px; y: 58px; width: parent.width - 220px; text: root.wifi_connected ? root.wifi_ssid : (root.wifi_enabled ? (root.wifi_busy ? "正在处理…" : "未连接") : "WiFi 已关闭"); font-size: 48px; font-weight: 700; color: root.night ? #ffffff : #000000; overflow: elide; }
                Text { x: 8px; y: 122px; width: parent.width - 24px; text: root.wifi_detail; font-size: 24px; color: root.night ? #cccccc : #333333; overflow: elide; }
                if root.wifi_connected : OceanButton {
                    x: parent.width - 196px; y: 44px; width: 184px; height: 68px;
                    label: "断开连接"; dark: root.night; filled: false; text_size: 28px;
                    clicked => { root.wifi-disconnect(); }
                }
            }
            // Available networks heading.
            Text { x: 52px; y: 272px; width: 320px; height: 56px; text: "可用网络"; font-size: 35px; font-weight: 700; color: root.night ? #ffffff : #000000; vertical-alignment: center; }
            Rectangle {
                // Right edge matches the hero "断开连接" button:
                // hero x=44 + (hero.width - 196 + 184) = screen width - 56.
                // Same horizontal box as the disconnect button (x=832, w=184, centre=924)
                // so centre alignment is exact. Vertical centre between the two rules:
                // upper y=265, lower y=364 -> 314.5; y=287 + 28 = 315.
                x: parent.width - 44px - 196px; y: 287px; width: 184px; height: 56px;
                border-radius: 8px;
                background: scan_action.pressed ? (root.night ? #707070 : #d8d8d8) : transparent;
                Text {
                    x: 0px; y: 0px; width: 100%; height: 100%;
                    text: "重新扫描"; font-size: 32px; font-weight: 700;
                    color: root.night ? #ffffff : #000000;
                    horizontal-alignment: center; vertical-alignment: center;
                }
                scan_action := TouchArea { clicked => { root.wifi-scan(); } }
            }
            Text { x: 52px; y: 328px; width: parent.width - 104px; text: root.wifi_scan_meta; font-size: 23px; color: root.night ? #bbbbbb : #444444; overflow: elide; }
            Rectangle { x: 44px; y: 364px; width: parent.width - 88px; height: 2px; background: root.night ? #888888 : #666666; }
            VerticalLayout {
                x: 44px; y: 366px; width: parent.width - 88px;
                spacing: 0px; alignment: start;
                for net in root.wifi_networks : WifiRow {
                    info: net;
                    dark: root.night;
                    clicked => { root.wifi-network-clicked(net.ssid); }
                }
            }
            if root.wifi_networks.length == 0 : Text {
                x: 52px; y: 430px; width: parent.width - 104px; height: 120px;
                text: root.wifi_enabled ? (root.wifi_busy ? "正在扫描附近网络…" : "没有发现网络，点“重新扫描”再试") : "WiFi 已关闭，打开右上角开关后扫描附近网络";
                font-size: 28px; color: root.night ? #cccccc : #333333; horizontal-alignment: center; vertical-alignment: center; wrap: word-wrap;
            }
            if root.wifi_notice != "" : Text {
                x: 52px; y: 1080px; width: parent.width - 104px;
                text: root.wifi_notice; font-size: 25px; font-weight: 700; color: root.night ? #ffffff : #000000; horizontal-alignment: center;
            }
            Rectangle { x: 44px; y: parent.height - 164px; width: parent.width - 88px; height: 2px; background: root.night ? #888888 : #666666; }
            Text {
                x: 48px; y: parent.height - 140px; width: parent.width - 96px; height: 110px;
                text: "已保存的网络会自动连接。点按其他网络可输入密码；点按当前网络可查看详情。";
                font-size: 24px; color: root.night ? #bbbbbb : #333333; wrap: word-wrap; vertical-alignment: top;
            }
        }

        // WiFi password sheet (overlays WiFi page).
        if root.subpage == 1 && root.wifi_password_open : Rectangle {
            x: 0px; y: 0px; width: 100%; height: 100%; background: #00000066;
            TouchArea { clicked => { } }
            Rectangle {
                x: 0px; y: parent.height - 680px; width: 100%; height: 680px;
                background: root.night ? #000000 : #ffffff;
                border-width: 0px;
                Rectangle { x: 0px; y: 0px; width: 100%; height: 2px; background: root.night ? #ffffff : #000000; }
                Rectangle { x: (parent.width - 64px) / 2; y: 16px; width: 64px; height: 6px; border-radius: 3px; background: root.night ? #444444 : #bdbdbd; }
                Text { x: 32px; y: 36px; width: parent.width - 170px; height: 48px; text: "连接到 " + root.wifi_selected_ssid; font-size: 38px; font-weight: 700; color: root.night ? #ffffff : #000000; vertical-alignment: center; overflow: elide; }
                PlainAction { x: parent.width - 128px; y: 30px; action_width: 96px; height: 58px; label: "取消"; dark: root.night; text_size: 29px; align: 1; clicked => { root.wifi-password-close(); } }
                Text { x: 32px; y: 86px; text: root.wifi_selected_secured ? "请输入 WiFi 密码" : "开放网络，无需密码"; font-size: 25px; color: root.night ? #cccccc : #333333; }
                Rectangle {
                    x: 28px; y: 122px; width: parent.width - 56px; height: 88px;
                    border-width: 2px; border-radius: 12px; border-color: root.night ? #ffffff : #000000; background: transparent;
                    Text {
                        x: 22px; y: 0px; width: parent.width - 150px; height: 84px;
                        text: root.wifi_password_count > 0 ? (root.wifi_password_visible ? root.wifi_password_plain : root.wifi_password_mask) : "输入密码";
                        font-size: root.wifi_password_count > 0 ? 36px : 30px;
                        color: root.wifi_password_count > 0 ? (root.night ? #ffffff : #000000) : (root.night ? #888888 : #888888);
                        vertical-alignment: center; overflow: elide;
                    }
                    PlainAction {
                        x: parent.width - 118px; y: 12px; action_width: 104px; height: 64px;
                        label: root.wifi_password_visible ? "隐藏" : "显示"; dark: root.night; text_size: 27px; align: 1;
                        clicked => { root.wifi-password-toggle-visible(); }
                    }
                }
                Text { x: 32px; y: 216px; width: parent.width - 64px; text: "密码仅交给系统 wifid 保存，不写入书架日志"; font-size: 22px; color: root.night ? #bbbbbb : #444444; }

                // On-screen keyboard: 4 rows, fixed key widths total <= 992 px inside 1016 px.
                if !root.wifi_symbol_page : VerticalLayout {
                    x: 28px; y: 252px; width: parent.width - 56px; spacing: 10px; alignment: start;
                    HorizontalLayout { spacing: 8px; alignment: center; vertical-stretch: 0;
                        KeyButton { label: root.wifi_key_shift ? "Q" : "q"; dark: root.night; clicked => { root.wifi-password-key(root.wifi_key_shift ? "Q" : "q"); } }
                        KeyButton { label: root.wifi_key_shift ? "W" : "w"; dark: root.night; clicked => { root.wifi-password-key(root.wifi_key_shift ? "W" : "w"); } }
                        KeyButton { label: root.wifi_key_shift ? "E" : "e"; dark: root.night; clicked => { root.wifi-password-key(root.wifi_key_shift ? "E" : "e"); } }
                        KeyButton { label: root.wifi_key_shift ? "R" : "r"; dark: root.night; clicked => { root.wifi-password-key(root.wifi_key_shift ? "R" : "r"); } }
                        KeyButton { label: root.wifi_key_shift ? "T" : "t"; dark: root.night; clicked => { root.wifi-password-key(root.wifi_key_shift ? "T" : "t"); } }
                        KeyButton { label: root.wifi_key_shift ? "Y" : "y"; dark: root.night; clicked => { root.wifi-password-key(root.wifi_key_shift ? "Y" : "y"); } }
                        KeyButton { label: root.wifi_key_shift ? "U" : "u"; dark: root.night; clicked => { root.wifi-password-key(root.wifi_key_shift ? "U" : "u"); } }
                        KeyButton { label: root.wifi_key_shift ? "I" : "i"; dark: root.night; clicked => { root.wifi-password-key(root.wifi_key_shift ? "I" : "i"); } }
                        KeyButton { label: root.wifi_key_shift ? "O" : "o"; dark: root.night; clicked => { root.wifi-password-key(root.wifi_key_shift ? "O" : "o"); } }
                        KeyButton { label: root.wifi_key_shift ? "P" : "p"; dark: root.night; clicked => { root.wifi-password-key(root.wifi_key_shift ? "P" : "p"); } }
                    }
                    HorizontalLayout { spacing: 8px; alignment: center; vertical-stretch: 0;
                        KeyButton { label: root.wifi_key_shift ? "A" : "a"; dark: root.night; clicked => { root.wifi-password-key(root.wifi_key_shift ? "A" : "a"); } }
                        KeyButton { label: root.wifi_key_shift ? "S" : "s"; dark: root.night; clicked => { root.wifi-password-key(root.wifi_key_shift ? "S" : "s"); } }
                        KeyButton { label: root.wifi_key_shift ? "D" : "d"; dark: root.night; clicked => { root.wifi-password-key(root.wifi_key_shift ? "D" : "d"); } }
                        KeyButton { label: root.wifi_key_shift ? "F" : "f"; dark: root.night; clicked => { root.wifi-password-key(root.wifi_key_shift ? "F" : "f"); } }
                        KeyButton { label: root.wifi_key_shift ? "G" : "g"; dark: root.night; clicked => { root.wifi-password-key(root.wifi_key_shift ? "G" : "g"); } }
                        KeyButton { label: root.wifi_key_shift ? "H" : "h"; dark: root.night; clicked => { root.wifi-password-key(root.wifi_key_shift ? "H" : "h"); } }
                        KeyButton { label: root.wifi_key_shift ? "J" : "j"; dark: root.night; clicked => { root.wifi-password-key(root.wifi_key_shift ? "J" : "j"); } }
                        KeyButton { label: root.wifi_key_shift ? "K" : "k"; dark: root.night; clicked => { root.wifi-password-key(root.wifi_key_shift ? "K" : "k"); } }
                        KeyButton { label: root.wifi_key_shift ? "L" : "l"; dark: root.night; clicked => { root.wifi-password-key(root.wifi_key_shift ? "L" : "l"); } }
                    }
                    HorizontalLayout { spacing: 8px; alignment: center; vertical-stretch: 0;
                        KeyButton { label: root.wifi_key_shift ? "小写" : "大写"; dark: root.night; key_width: 148px; key_text: 28px; clicked => { root.wifi_key_shift = !root.wifi_key_shift; } }
                        KeyButton { label: root.wifi_key_shift ? "Z" : "z"; dark: root.night; clicked => { root.wifi-password-key(root.wifi_key_shift ? "Z" : "z"); } }
                        KeyButton { label: root.wifi_key_shift ? "X" : "x"; dark: root.night; clicked => { root.wifi-password-key(root.wifi_key_shift ? "X" : "x"); } }
                        KeyButton { label: root.wifi_key_shift ? "C" : "c"; dark: root.night; clicked => { root.wifi-password-key(root.wifi_key_shift ? "C" : "c"); } }
                        KeyButton { label: root.wifi_key_shift ? "V" : "v"; dark: root.night; clicked => { root.wifi-password-key(root.wifi_key_shift ? "V" : "v"); } }
                        KeyButton { label: root.wifi_key_shift ? "B" : "b"; dark: root.night; clicked => { root.wifi-password-key(root.wifi_key_shift ? "B" : "b"); } }
                        KeyButton { label: root.wifi_key_shift ? "N" : "n"; dark: root.night; clicked => { root.wifi-password-key(root.wifi_key_shift ? "N" : "n"); } }
                        KeyButton { label: root.wifi_key_shift ? "M" : "m"; dark: root.night; clicked => { root.wifi-password-key(root.wifi_key_shift ? "M" : "m"); } }
                        KeyButton { label: "退格"; dark: root.night; key_width: 148px; key_text: 28px; clicked => { root.wifi-password-backspace(); } }
                    }
                    HorizontalLayout { spacing: 16px; alignment: center; vertical-stretch: 0;
                        KeyButton { label: "123"; dark: root.night; key_width: 148px; key_text: 31px; clicked => { root.wifi_symbol_page = true; } }
                        KeyButton { label: "空格"; dark: root.night; key_width: 566px; key_text: 30px; clicked => { root.wifi-password-key(" "); } }
                        KeyButton { label: root.wifi_selected_secured ? "连接" : "连接"; dark: root.night; filled: true; key_width: 268px; key_text: 31px; clicked => { root.wifi-password-connect(); } }
                    }
                }
                if root.wifi_symbol_page : VerticalLayout {
                    x: 28px; y: 252px; width: parent.width - 56px; spacing: 10px; alignment: start;
                    HorizontalLayout { spacing: 8px; alignment: center; vertical-stretch: 0;
                        KeyButton { label: "1"; dark: root.night; clicked => { root.wifi-password-key("1"); } }
                        KeyButton { label: "2"; dark: root.night; clicked => { root.wifi-password-key("2"); } }
                        KeyButton { label: "3"; dark: root.night; clicked => { root.wifi-password-key("3"); } }
                        KeyButton { label: "4"; dark: root.night; clicked => { root.wifi-password-key("4"); } }
                        KeyButton { label: "5"; dark: root.night; clicked => { root.wifi-password-key("5"); } }
                        KeyButton { label: "6"; dark: root.night; clicked => { root.wifi-password-key("6"); } }
                        KeyButton { label: "7"; dark: root.night; clicked => { root.wifi-password-key("7"); } }
                        KeyButton { label: "8"; dark: root.night; clicked => { root.wifi-password-key("8"); } }
                        KeyButton { label: "9"; dark: root.night; clicked => { root.wifi-password-key("9"); } }
                        KeyButton { label: "0"; dark: root.night; clicked => { root.wifi-password-key("0"); } }
                    }
                    HorizontalLayout { spacing: 8px; alignment: center; vertical-stretch: 0;
                        KeyButton { label: "!"; dark: root.night; clicked => { root.wifi-password-key("!"); } }
                        KeyButton { label: "@"; dark: root.night; clicked => { root.wifi-password-key("@"); } }
                        KeyButton { label: "#"; dark: root.night; clicked => { root.wifi-password-key("#"); } }
                        KeyButton { label: "$"; dark: root.night; clicked => { root.wifi-password-key("$"); } }
                        KeyButton { label: "%"; dark: root.night; clicked => { root.wifi-password-key("%"); } }
                        KeyButton { label: "^"; dark: root.night; clicked => { root.wifi-password-key("^"); } }
                        KeyButton { label: "&"; dark: root.night; clicked => { root.wifi-password-key("&"); } }
                        KeyButton { label: "*"; dark: root.night; clicked => { root.wifi-password-key("*"); } }
                        KeyButton { label: "("; dark: root.night; clicked => { root.wifi-password-key("("); } }
                        KeyButton { label: ")"; dark: root.night; clicked => { root.wifi-password-key(")"); } }
                    }
                    HorizontalLayout { spacing: 8px; alignment: center; vertical-stretch: 0;
                        KeyButton { label: "-"; dark: root.night; clicked => { root.wifi-password-key("-"); } }
                        KeyButton { label: "_"; dark: root.night; clicked => { root.wifi-password-key("_"); } }
                        KeyButton { label: "="; dark: root.night; clicked => { root.wifi-password-key("="); } }
                        KeyButton { label: "+"; dark: root.night; clicked => { root.wifi-password-key("+"); } }
                        KeyButton { label: "["; dark: root.night; clicked => { root.wifi-password-key("["); } }
                        KeyButton { label: "]"; dark: root.night; clicked => { root.wifi-password-key("]"); } }
                        KeyButton { label: "."; dark: root.night; clicked => { root.wifi-password-key("."); } }
                        KeyButton { label: "退格"; dark: root.night; key_width: 176px; key_text: 28px; clicked => { root.wifi-password-backspace(); } }
                    }
                    HorizontalLayout { spacing: 16px; alignment: center; vertical-stretch: 0;
                        KeyButton { label: "abc"; dark: root.night; key_width: 148px; key_text: 31px; clicked => { root.wifi_symbol_page = false; } }
                        KeyButton { label: "空格"; dark: root.night; key_width: 566px; key_text: 30px; clicked => { root.wifi-password-key(" "); } }
                        KeyButton { label: "连接"; dark: root.night; filled: true; key_width: 268px; key_text: 31px; clicked => { root.wifi-password-connect(); } }
                    }
                }
            }
        }

        // ================= Physical page keys sub page =================
        if root.subpage == 2 : Rectangle {
            x: 0; y: 0; width: 100%; height: 100%; background: root.night ? #000000 : #ffffff;
            Rectangle {
                x: 0px; y: 0px; width: 100%; height: 112px;
                background: root.night ? #000000 : #ffffff;
                Rectangle { x: 0px; y: 110px; width: 100%; height: 2px; background: root.night ? #ffffff : #000000; }
                PlainAction { x: 28px; y: 21px; action_width: 112px; height: 68px; label: "返回"; dark: root.night; text_size: 40px; align: 1; clicked => { root.user-activity(); root.subpage = 0; } }
                Text { x: 180px; y: 0px; height: 110px; text: "实体翻页键"; font-size: 46px; font-weight: 700; color: root.night ? #ffffff : #000000; vertical-alignment: center; }
            }
            VerticalLayout {
                x: 44px; y: 112px; width: parent.width - 88px; spacing: 0px; alignment: start;
                Text { text: "键 A = 竖持时的上键    键 B = 竖持时的下键"; font-size: 25px; color: root.night ? #cccccc : #333333; padding-left: 10px; padding-top: 26px; padding-bottom: 14px; }
                Text { text: "按键方向（按屏幕方向）"; font-size: 26px; color: root.night ? #cccccc : #333333; padding-left: 10px; padding-top: 22px; padding-bottom: 12px; }
                Rectangle { width: 100%; height: 2px; background: root.night ? #ffffff : #000000; vertical-stretch: 0; }
                // 0° standard
                Rectangle { height: root.width > root.height ? 124px : 148px; width: 100%; background: transparent; vertical-stretch: 0;
                    Rectangle { x: 0px; y: root.width > root.height ? 123px : 147px; width: 100%; height: 2px; background: root.night ? #888888 : #666666; }
                    Text { x: 12px; y: root.width > root.height ? 16px : 20px; text: "竖屏 0°"; font-size: root.width > root.height ? 33px : 36px; font-weight: 700; color: root.night ? #ffffff : #000000; }
                    Text { x: 12px; y: root.width > root.height ? 72px : 80px; text: root.pk_mode_0 == 2 ? "该方向不翻页" : root.pk_detail_0; font-size: root.width > root.height ? 24px : 27px; color: root.night ? #cccccc : #333333; }
                    HorizontalLayout { x: parent.width - 376px; y: root.width > root.height ? 28px : 40px; width: 368px; height: 68px; spacing: 6px; vertical-stretch: 0;
                        OceanButton { label: "标准"; dark: root.night; filled: root.pk_mode_0 == 0; text_size: root.width > root.height ? 27px : 29px; btn_height: 68px; clicked => { root.set-pagekey-mode(0, 0); } }
                        OceanButton { label: "互换"; dark: root.night; filled: root.pk_mode_0 == 1; text_size: root.width > root.height ? 27px : 29px; btn_height: 68px; clicked => { root.set-pagekey-mode(0, 1); } }
                        OceanButton { label: "关闭"; dark: root.night; filled: root.pk_mode_0 == 2; text_size: root.width > root.height ? 27px : 29px; btn_height: 68px; clicked => { root.set-pagekey-mode(0, 2); } }
                    }
                }
                Rectangle { height: root.width > root.height ? 124px : 148px; width: 100%; background: transparent; vertical-stretch: 0;
                    Rectangle { x: 0px; y: root.width > root.height ? 123px : 147px; width: 100%; height: 2px; background: root.night ? #888888 : #666666; }
                    Text { x: 12px; y: root.width > root.height ? 16px : 20px; text: "横屏 90°"; font-size: root.width > root.height ? 33px : 36px; font-weight: 700; color: root.night ? #ffffff : #000000; }
                    Text { x: 12px; y: root.width > root.height ? 72px : 80px; text: root.pk_mode_1 == 2 ? "该方向不翻页" : root.pk_detail_1; font-size: root.width > root.height ? 24px : 27px; color: root.night ? #cccccc : #333333; }
                    HorizontalLayout { x: parent.width - 376px; y: root.width > root.height ? 28px : 40px; width: 368px; height: 68px; spacing: 6px; vertical-stretch: 0;
                        OceanButton { label: "标准"; dark: root.night; filled: root.pk_mode_1 == 0; text_size: root.width > root.height ? 27px : 29px; btn_height: 68px; clicked => { root.set-pagekey-mode(1, 0); } }
                        OceanButton { label: "互换"; dark: root.night; filled: root.pk_mode_1 == 1; text_size: root.width > root.height ? 27px : 29px; btn_height: 68px; clicked => { root.set-pagekey-mode(1, 1); } }
                        OceanButton { label: "关闭"; dark: root.night; filled: root.pk_mode_1 == 2; text_size: root.width > root.height ? 27px : 29px; btn_height: 68px; clicked => { root.set-pagekey-mode(1, 2); } }
                    }
                }
                Rectangle { height: root.width > root.height ? 124px : 148px; width: 100%; background: transparent; vertical-stretch: 0;
                    Rectangle { x: 0px; y: root.width > root.height ? 123px : 147px; width: 100%; height: 2px; background: root.night ? #888888 : #666666; }
                    Text { x: 12px; y: root.width > root.height ? 16px : 20px; text: "竖屏 180°"; font-size: root.width > root.height ? 33px : 36px; font-weight: 700; color: root.night ? #ffffff : #000000; }
                    Text { x: 12px; y: root.width > root.height ? 72px : 80px; text: root.pk_mode_2 == 2 ? "该方向不翻页" : root.pk_detail_2; font-size: root.width > root.height ? 24px : 27px; color: root.night ? #cccccc : #333333; }
                    HorizontalLayout { x: parent.width - 376px; y: root.width > root.height ? 28px : 40px; width: 368px; height: 68px; spacing: 6px; vertical-stretch: 0;
                        OceanButton { label: "标准"; dark: root.night; filled: root.pk_mode_2 == 0; text_size: root.width > root.height ? 27px : 29px; btn_height: 68px; clicked => { root.set-pagekey-mode(2, 0); } }
                        OceanButton { label: "互换"; dark: root.night; filled: root.pk_mode_2 == 1; text_size: root.width > root.height ? 27px : 29px; btn_height: 68px; clicked => { root.set-pagekey-mode(2, 1); } }
                        OceanButton { label: "关闭"; dark: root.night; filled: root.pk_mode_2 == 2; text_size: root.width > root.height ? 27px : 29px; btn_height: 68px; clicked => { root.set-pagekey-mode(2, 2); } }
                    }
                }
                Rectangle { height: root.width > root.height ? 124px : 148px; width: 100%; background: transparent; vertical-stretch: 0;
                    Rectangle { x: 0px; y: root.width > root.height ? 123px : 147px; width: 100%; height: 2px; background: root.night ? #888888 : #666666; }
                    Text { x: 12px; y: root.width > root.height ? 16px : 20px; text: "横屏 270°"; font-size: root.width > root.height ? 33px : 36px; font-weight: 700; color: root.night ? #ffffff : #000000; }
                    Text { x: 12px; y: root.width > root.height ? 72px : 80px; text: root.pk_mode_3 == 2 ? "该方向不翻页" : root.pk_detail_3; font-size: root.width > root.height ? 24px : 27px; color: root.night ? #cccccc : #333333; }
                    HorizontalLayout { x: parent.width - 376px; y: root.width > root.height ? 28px : 40px; width: 368px; height: 68px; spacing: 6px; vertical-stretch: 0;
                        OceanButton { label: "标准"; dark: root.night; filled: root.pk_mode_3 == 0; text_size: root.width > root.height ? 27px : 29px; btn_height: 68px; clicked => { root.set-pagekey-mode(3, 0); } }
                        OceanButton { label: "互换"; dark: root.night; filled: root.pk_mode_3 == 1; text_size: root.width > root.height ? 27px : 29px; btn_height: 68px; clicked => { root.set-pagekey-mode(3, 1); } }
                        OceanButton { label: "关闭"; dark: root.night; filled: root.pk_mode_3 == 2; text_size: root.width > root.height ? 27px : 29px; btn_height: 68px; clicked => { root.set-pagekey-mode(3, 2); } }
                    }
                }
                Text { text: "生效范围"; font-size: 26px; color: root.night ? #cccccc : #333333; padding-left: 10px; padding-top: 24px; padding-bottom: 12px; }
                Rectangle { width: 100%; height: 2px; background: root.night ? #ffffff : #000000; vertical-stretch: 0; }
                MyRow { compact: root.width > root.height;
                    label: "在书架页翻页";
                    sub: "关闭后，实体键只在阅读页翻页";
                    dark: root.night;
                    trailing: 2;
                    checked: root.shelf_pagekeys;
                    clicked => { root.toggle-shelf-pagekeys(); }
                }
                Text { text: "标准 = 默认手感　互换 = A/B 对调　关闭 = 该方向不翻页"; font-size: 25px; color: root.night ? #bbbbbb : #333333; padding-left: 10px; padding-top: 28px; }
                Text { text: "设置保存在设备本地，书架与阅读页共用；开启横屏旋转后按当前显示方向生效。"; font-size: 24px; color: root.night ? #bbbbbb : #333333; padding-left: 10px; padding-top: 12px; wrap: word-wrap; }
            }
        }

        // ================= Dialogs =================
        if root.dialog_stage > 0 : Rectangle {
            x: 0; y: 0; width: 100%; height: 100%; background: #00000080;
            TouchArea { clicked => { } }
        }

        if root.dialog_stage == 1 : Rectangle {
            x: (root.width - 928px) / 2; y: (root.height - 520px) / 2; width: 928px; height: 520px;
            border-width: 2px; border-radius: 16px; border-color: root.night ? #ffffff : #000000;
            background: root.night ? #000000 : #ffffff;
            VerticalLayout { padding: 36px; spacing: 20px; alignment: start;
                Text { text: "文件操作"; font-size: 40px; font-weight: 700; color: root.night ? #ffffff : #000000; }
                Text { text: root.menu_title; font-size: 29px; color: root.night ? #ffffff : #000000; overflow: elide; }
                Rectangle { height: 2px; background: root.night ? #ffffff : #000000; }
                OceanButton { label: "删除文件"; dark: root.night; filled: true; btn_height: 72px; clicked => { root.dialog_stage = 2; } }
                OceanButton { label: "取消"; dark: root.night; btn_height: 72px; clicked => { root.dialog_stage = 0; } }
            }
        }
        if root.dialog_stage == 2 : Rectangle {
            x: (root.width - 944px) / 2; y: (root.height - 540px) / 2; width: 944px; height: 540px;
            border-width: 2px; border-radius: 16px; border-color: root.night ? #ffffff : #000000;
            background: root.night ? #000000 : #ffffff;
            VerticalLayout { padding: 36px; spacing: 18px; alignment: start;
                Text { text: "确认删除文件？"; font-size: 40px; font-weight: 700; color: root.night ? #ffffff : #000000; }
                Text { text: root.menu_title; font-size: 29px; color: root.night ? #ffffff : #000000; overflow: elide; }
                Text { text: "将从本机删除该文件，操作不可撤销。"; font-size: 26px; color: root.night ? #cccccc : #333333; wrap: word-wrap; }
                HorizontalLayout { spacing: 16px; vertical-stretch: 0;
                    OceanButton { label: "取消"; dark: root.night; btn_height: 72px; clicked => { root.dialog_stage = 0; } }
                    OceanButton { label: "确认删除"; dark: root.night; filled: true; btn_height: 72px; clicked => { root.dialog_stage = 0; root.delete-book(root.menu_path); } }
                }
            }
        }
        if root.dialog_stage == 3 : Rectangle {
            x: (root.width - 928px) / 2; y: (root.height - 620px) / 2; width: 928px; height: 620px;
            border-width: 2px; border-radius: 16px; border-color: root.night ? #ffffff : #000000;
            background: root.night ? #000000 : #ffffff;
            VerticalLayout { padding: 36px; spacing: 20px; alignment: start;
                Text { text: "重启"; font-size: 40px; font-weight: 700; color: root.night ? #ffffff : #000000; }
                Text { text: "请选择重启后的系统"; font-size: 28px; color: root.night ? #cccccc : #333333; }
                Rectangle { height: 2px; background: root.night ? #ffffff : #000000; }
                OceanButton { label: "重启 Rust 书架"; dark: root.night; btn_height: 76px; clicked => { root.dialog_stage = 4; } }
                OceanButton { label: "重启回原厂系统"; dark: root.night; filled: true; btn_height: 76px; clicked => { root.dialog_stage = 5; } }
                OceanButton { label: "取消"; dark: root.night; btn_height: 76px; clicked => { root.dialog_stage = 0; } }
            }
        }
        if root.dialog_stage == 4 : Rectangle {
            x: (root.width - 944px) / 2; y: (root.height - 470px) / 2; width: 944px; height: 470px;
            border-width: 2px; border-radius: 16px; border-color: root.night ? #ffffff : #000000;
            background: root.night ? #000000 : #ffffff;
            VerticalLayout { padding: 36px; spacing: 20px; alignment: start;
                Text { text: "确认重启 Rust 书架？"; font-size: 40px; font-weight: 700; color: root.night ? #ffffff : #000000; }
                Text { text: "设备将立即重启，开机后自动回到 Rust 独占书架。"; font-size: 28px; color: root.night ? #cccccc : #333333; wrap: word-wrap; }
                HorizontalLayout { spacing: 16px; vertical-stretch: 0;
                    OceanButton { label: "取消"; dark: root.night; btn_height: 72px; clicked => { root.dialog_stage = 0; } }
                    OceanButton { label: "确认重启"; dark: root.night; filled: true; btn_height: 72px; clicked => { root.dialog_stage = 0; root.reboot-rust(); } }
                }
            }
        }
        if root.dialog_stage == 5 : Rectangle {
            x: (root.width - 944px) / 2; y: (root.height - 490px) / 2; width: 944px; height: 490px;
            border-width: 2px; border-radius: 16px; border-color: root.night ? #ffffff : #000000;
            background: root.night ? #000000 : #ffffff;
            VerticalLayout { padding: 36px; spacing: 20px; alignment: start;
                Text { text: "确认重启回原厂系统？"; font-size: 40px; font-weight: 700; color: root.night ? #ffffff : #000000; }
                Text { text: "设备将立即重启并进入原厂系统，本次开机跳过 Rust 独占会话。"; font-size: 28px; color: root.night ? #cccccc : #333333; wrap: word-wrap; }
                HorizontalLayout { spacing: 16px; vertical-stretch: 0;
                    OceanButton { label: "取消"; dark: root.night; btn_height: 72px; clicked => { root.dialog_stage = 0; } }
                    OceanButton { label: "确认重启"; dark: root.night; filled: true; btn_height: 72px; clicked => { root.dialog_stage = 0; root.exit-app(); } }
                }
            }
        }
        if root.dialog_stage == 6 : Rectangle {
            x: 36px; y: root.height - 800px; width: root.width - 72px; height: 800px;
            border-width: 2px; border-radius: 16px; border-color: root.night ? #ffffff : #000000;
            background: root.night ? #000000 : #ffffff;
            VerticalLayout { padding: 32px; spacing: 13px; alignment: start;
                Text { text: "亮度与显示"; font-size: 40px; font-weight: 700; color: root.night ? #ffffff : #000000; }
                Text { text: root.brightness_text + "  ·  " + Math.round(root.brightness_fraction * 100) + "%"; font-size: 34px; font-weight: 700; color: root.night ? #ffffff : #000000; }
                Rectangle {
                    width: 100%; height: 34px; border-width: 2px; border-radius: 9px; border-color: root.night ? #ffffff : #000000; background: transparent; vertical-stretch: 0;
                    Rectangle { x: 4px; y: 4px; width: (parent.width - 8px) * root.brightness_fraction; height: parent.height - 8px; border-radius: 4px; background: root.night ? #ffffff : #000000; }
                }
                HorizontalLayout { spacing: 14px; vertical-stretch: 0;
                    OceanButton { label: "− 调暗"; dark: root.night; btn_height: 72px; clicked => { root.brightness-step(-1); } }
                    OceanButton { label: "+ 调亮"; dark: root.night; btn_height: 72px; clicked => { root.brightness-step(1); } }
                }
                HorizontalLayout { spacing: 10px; vertical-stretch: 0;
                    OceanButton { label: "关灯"; dark: root.night; btn_height: 68px; text_size: 26px; clicked => { root.brightness-preset(0); } }
                    OceanButton { label: "25%"; dark: root.night; btn_height: 68px; text_size: 26px; clicked => { root.brightness-preset(25); } }
                    OceanButton { label: "50%"; dark: root.night; btn_height: 68px; text_size: 26px; clicked => { root.brightness-preset(50); } }
                    OceanButton { label: "75%"; dark: root.night; btn_height: 68px; text_size: 26px; clicked => { root.brightness-preset(75); } }
                    OceanButton { label: "100%"; dark: root.night; btn_height: 68px; text_size: 26px; clicked => { root.brightness-preset(100); } }
                }
                Rectangle { width: 100%; height: 2px; background: root.night ? #ffffff : #000000; }
                Text { text: root.night ? "显示模式：夜间反显" : "显示模式：日间正色"; font-size: 30px; font-weight: 700; color: root.night ? #ffffff : #000000; }
                HorizontalLayout { spacing: 14px; vertical-stretch: 0;
                    OceanButton { label: "日间正色"; dark: root.night; filled: !root.night; btn_height: 70px; clicked => { if (root.night) { root.toggle-night(); } } }
                    OceanButton { label: "夜间反显"; dark: root.night; filled: root.night; btn_height: 70px; clicked => { if (!root.night) { root.toggle-night(); } } }
                }
                OceanButton { label: "关闭"; dark: root.night; filled: true; btn_height: 70px; clicked => { root.dialog_stage = 0; } }
            }
        }

        // WiFi transfer panel.
        if root.dialog_stage == 7 : Rectangle {
            x: (root.width - 944px) / 2; y: (root.height - 600px) / 2; width: 944px; height: 600px;
            border-width: 2px; border-radius: 16px; border-color: root.night ? #ffffff : #000000;
            background: root.night ? #000000 : #ffffff;
            VerticalLayout { padding: 36px; spacing: 20px; alignment: start;
                Text { text: "WiFi 传书"; font-size: 40px; font-weight: 700; color: root.night ? #ffffff : #000000; }
                Text { text: root.send_status; font-size: 29px; font-weight: 700; color: root.night ? #ffffff : #000000; wrap: word-wrap; }
                Text { text: root.send_running ? "设备已开始监听。请让电脑或手机连接同一 WiFi，在浏览器打开上面的地址上传书籍；停止传书或打开书籍时会自动结束服务。" : "启动后，设备会在同一 WiFi 下提供一个上传地址，用电脑或手机的浏览器访问即可传书。"; font-size: 26px; color: root.night ? #cccccc : #333333; wrap: word-wrap; }
                Rectangle { height: 2px; background: root.night ? #ffffff : #000000; }
                OceanButton { label: root.send_running ? "停止传书" : "启动传书"; dark: root.night; filled: true; btn_height: 76px; clicked => { root.toggle-send(); } }
                OceanButton { label: "关闭"; dark: root.night; btn_height: 76px; clicked => { root.dialog_stage = 0; } }
            }
        }

        if root.sleep_mode : ShelfSleepScreen {
            clock_text: root.clock_text;
            battery_text: root.battery_text;
            wake => { root.wake-from-sleep(); }
        }
    }
}
