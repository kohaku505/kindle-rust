slint::slint! {
    struct ReaderTextItem {
        x: length,
        y: length,
        w: length,
        label: string,
        size: length,
        ink: color,
        bold: bool,
        italic: bool,
        spacing: length,
    }

    struct ReaderRectItem {
        x: length,
        y: length,
        w: length,
        h: length,
        ink: color,
    }

    struct ReaderImageItem {
        x: length,
        y: length,
        w: length,
        h: length,
        source: image,
    }

    component ReaderButton inherits Rectangle {
        in property <string> label;
        in property <bool> dark: false;
        in property <bool> filled: false;
        in property <length> text_size: 28px;
        callback clicked();
        height: 68px;
        border-width: 2px;
        border-radius: 10px;
        border-color: root.dark ? #ffffff : #000000;
        background: touch.pressed
            ? (root.dark ? #707070 : #b4b4b4)
            : root.filled
                ? (root.dark ? #ffffff : #000000)
                : (root.dark ? #000000 : #ffffff);
        Text { font-family: "Noto Sans SC";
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
        touch := TouchArea { clicked => { root.clicked(); } }
    }

    component ReaderAction inherits Rectangle {
        in property <string> label;
        in property <bool> dark: false;
        in property <length> text_size: 33px;
        callback clicked();
        height: 68px;
        border-radius: 8px;
        background: touch.pressed ? (root.dark ? #707070 : #d8d8d8) : transparent;
        Text { font-family: "Noto Sans SC";
            width: 100%;
            height: 100%;
            text: root.label;
            font-size: root.text_size;
            font-weight: 700;
            color: root.dark ? #ffffff : #000000;
            horizontal-alignment: center;
            vertical-alignment: center;
        }
        touch := TouchArea { clicked => { root.clicked(); } }
    }

    export component ReaderWindow inherits Window {
        in-out property <string> book_title: "";
        in-out property <string> clock_text: "--:--";
        in-out property <int> page: 1;
        in-out property <int> page_count: 1;
        in-out property <int> progress_percent: 0;
        in-out property <bool> paginating: false;
        in-out property <length> body_size: 38px;
        in-out property <float> line_factor: 1.25;
        in-out property <length> side_padding: 48px;
        in-out property <length> paragraph_gap: 0px;
        in-out property <bool> night: false;
        in-out property <bool> justify_text: true;
        in-out property <bool> indent_text: true;
        in-out property <bool> menu_open: false;
        in-out property <bool> allow_landscape: false;
        in-out property <bool> chrome_visible: false;
        in-out property <bool> toc_open: false;
        in-out property <[string]> toc_titles;
        in-out property <string> toc_page_label: "";
        in-out property <[ReaderTextItem]> page_lines;
        in-out property <[ReaderRectItem]> page_rects;
        in-out property <[ReaderImageItem]> page_images;
        in-out property <bool> loading: false;
        in-out property <int> load_percent: 0;
        in-out property <float> load_fraction: 0.0;
        in-out property <string> load_message: "正在打开…";
        in-out property <string> load_file: "";
        in-out property <bool> sleep_mode: false;
        in-out property <bool> sleep_has_cover: false;
        in-out property <image> sleep_cover;
        in-out property <string> sleep_title: "";
        in-out property <string> reader_font_family: "Noto Sans SC";
        in-out property <string> reader_font_label: "思源黑体";
        in-out property <string> reader_font_key: "hei";
        in-out property <bool> font_menu_open: false;
        in-out property <length> extra_spacing: 1px;
        in-out property <int> font_bold_level: 0;
        // Dynamic widths so the settings sheet also spans correctly in 1448px landscape.
        property <length> toggle_w: (root.width - 108px) / 4;
        property <length> bright_w: (root.width - 86px) / 2;

        callback prev_page();
        callback next_page();
        callback toggle_chrome();
        callback toggle_menu();
        callback font_down();
        callback font_up();
        callback line_down();
        callback line_up();
        callback margin_down();
        callback margin_up();
        callback paragraph_down();
        callback paragraph_up();
        callback toggle_night();
        callback brightness_up();
        callback brightness_down();
        callback toggle_justify();
        callback toggle_indent();
        callback toggle_landscape_rotation();
        callback open_toc();
        callback close_toc();
        callback toc_prev();
        callback toc_next();
        callback jump_toc(index: int);
        callback exit_app();
        callback wake_from_sleep();
        callback gesture(dx: length, dy: length, zone: int);
        callback open_font_menu();
        callback close_font_menu();
        callback select_font(key: string);
        callback spacing_down();
        callback spacing_up();
        callback bold_down();
        callback bold_up();

        background: root.night ? #000000 : #ffffff;

        // ---- exact positioned page content (unchanged layout semantics) ----
        for item in root.page_rects : Rectangle {
            x: item.x; y: item.y; width: item.w; height: item.h; background: item.ink;
        }
        for item in root.page_lines : Text {
            x: item.x; y: item.y; width: item.w + 12px; height: item.size * 1.55;
            text: item.label; font-family: root.reader_font_family; font-size: item.size; font-weight: 400; font-italic: item.italic;
            color: item.ink; letter-spacing: item.spacing; wrap: no-wrap; overflow: clip;
            horizontal-alignment: left; vertical-alignment: top;
        }
        for item in root.page_lines : Rectangle {
            x: item.x; y: item.y; width: item.w + 12px; height: item.size * 1.55;
            background: transparent;
            // Keep publisher/CSS bold headings at the original single +1px overprint.
            if item.bold && root.font_bold_level == 0 : Text {
                x: 1px; y: 0; width: item.w + 12px; height: item.size * 1.55;
                text: item.label; font-family: root.reader_font_family; font-size: item.size; font-weight: 400; font-italic: item.italic;
                color: item.ink; letter-spacing: item.spacing; wrap: no-wrap; overflow: clip;
                horizontal-alignment: left; vertical-alignment: top;
            }
            // User "加粗": symmetric sub-pixel emboldening instead of the old
            // one-sided integer-pixel smear. Two faint edge copies thicken both
            // sides of vertical stems evenly without visibly doubling glyphs.
            if root.font_bold_level >= 1 : Text {
                x: -0.45px; y: 0; width: item.w + 12px; height: item.size * 1.55;
                text: item.label; font-family: root.reader_font_family; font-size: item.size; font-weight: 400; font-italic: item.italic;
                color: item.ink; letter-spacing: item.spacing; wrap: no-wrap; overflow: clip;
                horizontal-alignment: left; vertical-alignment: top;
            }
            if root.font_bold_level >= 1 : Text {
                x: 0.45px; y: 0; width: item.w + 12px; height: item.size * 1.55;
                text: item.label; font-family: root.reader_font_family; font-size: item.size; font-weight: 400; font-italic: item.italic;
                color: item.ink; letter-spacing: item.spacing; wrap: no-wrap; overflow: clip;
                horizontal-alignment: left; vertical-alignment: top;
            }
            // User "特粗": extend symmetrically to +/-0.85px.
            if root.font_bold_level >= 2 : Text {
                x: -0.85px; y: 0; width: item.w + 12px; height: item.size * 1.55;
                text: item.label; font-family: root.reader_font_family; font-size: item.size; font-weight: 400; font-italic: item.italic;
                color: item.ink; letter-spacing: item.spacing; wrap: no-wrap; overflow: clip;
                horizontal-alignment: left; vertical-alignment: top;
            }
            if root.font_bold_level >= 2 : Text {
                x: 0.85px; y: 0; width: item.w + 12px; height: item.size * 1.55;
                text: item.label; font-family: root.reader_font_family; font-size: item.size; font-weight: 400; font-italic: item.italic;
                color: item.ink; letter-spacing: item.spacing; wrap: no-wrap; overflow: clip;
                horizontal-alignment: left; vertical-alignment: top;
            }
        }
        for item in root.page_images : Image {
            x: item.x; y: item.y; width: item.w; height: item.h; source: item.source; image-fit: contain;
        }

        // ---- immersive footer: 2px progress line + centered page/progress + clock ----
        if !root.chrome_visible : Rectangle {
            x: 0px; y: root.height - 50px; width: 100%; height: 50px; background: transparent;
            Rectangle { x: 0px; y: 0px; width: 100%; height: 2px; background: root.night ? #555555 : #d0d0d0; }
            Rectangle { x: 0px; y: 0px; width: parent.width * root.progress_percent / 100; height: 2px; background: root.night ? #ffffff : #000000; }
            Text { font-family: "Noto Sans SC";
                x: 0px; y: 0px; width: 100%; height: 48px;
                text: root.paginating ? "正在分页…" : "第 " + root.page + " / " + root.page_count + " 页 · " + root.progress_percent + "%";
                font-size: 23px; font-weight: 700;
                color: root.night ? #dddddd : #333333;
                horizontal-alignment: center; vertical-alignment: center;
            }
            Text { font-family: "Noto Sans SC";
                x: 0px; y: 0px; width: parent.width - 40px; height: 48px;
                text: root.clock_text; font-size: 23px; font-weight: 700;
                color: root.night ? #dddddd : #333333;
                horizontal-alignment: right; vertical-alignment: center;
            }
        }

        // ---- reading gesture zones: left 24% / centre 52% / right 24% ----
        TouchArea {
            x: 0px; y: 0px; width: 24%; height: 100%;
            pointer-event(event) => {
                if (event.kind == PointerEventKind.up) {
                    root.gesture(self.mouse-x - self.pressed-x, self.mouse-y - self.pressed-y, 0);
                }
            }
        }
        TouchArea {
            x: parent.width * 0.24; y: 0px; width: parent.width * 0.52; height: 100%;
            pointer-event(event) => {
                if (event.kind == PointerEventKind.up) {
                    root.gesture(self.mouse-x - self.pressed-x, self.mouse-y - self.pressed-y, 1);
                }
            }
        }
        TouchArea {
            x: parent.width * 0.76; y: 0px; width: parent.width * 0.24; height: 100%;
            pointer-event(event) => {
                if (event.kind == PointerEventKind.up) {
                    root.gesture(self.mouse-x - self.pressed-x, self.mouse-y - self.pressed-y, 2);
                }
            }
        }

        // Dim the reading page while the settings sheet is open. Top bar is drawn later.
        if root.menu_open : Rectangle {
            x: 0px; y: 0px; width: 100%; height: 100%; background: #00000044;
            TouchArea { clicked => { } }
        }

        // ---- top chrome: 返回 / book / 目录 / 设置（收起） ----
        if root.chrome_visible : Rectangle {
            x: 0px; y: 0px; width: 100%; height: 112px;
            background: root.night ? #000000 : #ffffff;
            Rectangle { x: 0px; y: 110px; width: 100%; height: 2px; background: root.night ? #ffffff : #000000; }
            ReaderAction {
                x: 28px; y: 21px; width: 112px; height: 68px;
                label: "退出"; dark: root.night; text_size: 33px;
                clicked => { root.exit_app(); }
            }
            Text { font-family: "Noto Sans SC";
                x: 160px; y: 0px; width: parent.width - 160px - 300px; height: 110px;
                text: root.book_title; font-size: 33px; font-weight: 700;
                color: root.night ? #ffffff : #000000;
                vertical-alignment: center; overflow: elide;
            }
            ReaderAction {
                x: parent.width - 28px - 108px; y: 21px; width: 108px; height: 68px;
                label: root.menu_open ? "收起" : "设置"; dark: root.night; text_size: 31px;
                clicked => { root.toggle_menu(); }
            }
            ReaderAction {
                x: parent.width - 28px - 108px - 108px; y: 21px; width: 108px; height: 68px;
                label: "目录"; dark: root.night; text_size: 31px;
                clicked => { root.open_toc(); }
            }
        }

        // ---- Ocean-style reading settings sheet ----
        if root.menu_open : Rectangle {
            x: 0px; y: root.height - 924px; width: 100%; height: 924px;
            background: root.night ? #000000 : #ffffff;
            border-width: 0px;
            border-radius: 22px;
            Rectangle { x: 0px; y: 0px; width: 100%; height: 2px; background: root.night ? #ffffff : #000000; }
            Rectangle { x: (parent.width - 64px) / 2; y: 16px; width: 64px; height: 6px; border-radius: 3px; background: #999999; }
            Text { font-family: "Noto Sans SC"; x: 36px; y: 34px; height: 52px; text: "阅读设置"; font-size: 36px; font-weight: 700; color: root.night ? #ffffff : #000000; vertical-alignment: center; }
            ReaderAction {
                x: parent.width - 36px - 104px; y: 28px; width: 104px; height: 60px;
                label: "收起"; dark: root.night; text_size: 29px;
                clicked => { root.toggle_menu(); }
            }

            // Row: 字体
            Text { font-family: "Noto Sans SC"; x: 36px; y: 96px; width: 300px; height: 84px; text: "字体"; font-size: 32px; font-weight: 700; color: root.night ? #ffffff : #000000; vertical-alignment: center; }
            ReaderButton { x: parent.width - 36px - 280px; y: 104px; width: 280px; height: 68px; label: root.reader_font_label + "  ›"; dark: root.night; text_size: 30px; clicked => { root.open_font_menu(); } }
            Rectangle { x: 36px; y: 179px; width: parent.width - 72px; height: 2px; background: root.night ? #888888 : #666666; }

            // Row: 字号
            Rectangle { x: 36px; y: 263px; width: parent.width - 72px; height: 2px; background: root.night ? #888888 : #666666; }
            Text { font-family: "Noto Sans SC"; x: 36px; y: 180px; width: 300px; height: 84px; text: "字号"; font-size: 32px; font-weight: 700; color: root.night ? #ffffff : #000000; vertical-alignment: center; }
            ReaderButton { x: parent.width - 36px - 366px; y: 188px; width: 84px; height: 68px; label: "A−"; dark: root.night; clicked => { root.font_down(); } }
            Text { font-family: "Noto Sans SC"; x: parent.width - 36px - 268px; y: 180px; width: 170px; height: 84px; text: Math.round(root.body_size / 1px) + " px"; font-size: 30px; font-weight: 700; color: root.night ? #ffffff : #000000; horizontal-alignment: center; vertical-alignment: center; }
            ReaderButton { x: parent.width - 36px - 84px; y: 188px; width: 84px; height: 68px; label: "A+"; dark: root.night; clicked => { root.font_up(); } }

            // Row: 行距
            Rectangle { x: 36px; y: 347px; width: parent.width - 72px; height: 2px; background: root.night ? #888888 : #666666; }
            Text { font-family: "Noto Sans SC"; x: 36px; y: 264px; width: 300px; height: 84px; text: "行距"; font-size: 32px; font-weight: 700; color: root.night ? #ffffff : #000000; vertical-alignment: center; }
            ReaderButton { x: parent.width - 36px - 366px; y: 272px; width: 84px; height: 68px; label: "−"; dark: root.night; text_size: 36px; clicked => { root.line_down(); } }
            Text { font-family: "Noto Sans SC"; x: parent.width - 36px - 268px; y: 264px; width: 170px; height: 84px; text: Math.round(root.line_factor * 100) + "%"; font-size: 30px; font-weight: 700; color: root.night ? #ffffff : #000000; horizontal-alignment: center; vertical-alignment: center; }
            ReaderButton { x: parent.width - 36px - 84px; y: 272px; width: 84px; height: 68px; label: "+"; dark: root.night; text_size: 36px; clicked => { root.line_up(); } }

            // Row: 边距
            Rectangle { x: 36px; y: 431px; width: parent.width - 72px; height: 2px; background: root.night ? #888888 : #666666; }
            Text { font-family: "Noto Sans SC"; x: 36px; y: 348px; width: 300px; height: 84px; text: "边距"; font-size: 32px; font-weight: 700; color: root.night ? #ffffff : #000000; vertical-alignment: center; }
            ReaderButton { x: parent.width - 36px - 366px; y: 356px; width: 84px; height: 68px; label: "−"; dark: root.night; text_size: 36px; clicked => { root.margin_down(); } }
            Text { font-family: "Noto Sans SC"; x: parent.width - 36px - 268px; y: 348px; width: 170px; height: 84px; text: Math.round(root.side_padding / 1px) + " px"; font-size: 30px; font-weight: 700; color: root.night ? #ffffff : #000000; horizontal-alignment: center; vertical-alignment: center; }
            ReaderButton { x: parent.width - 36px - 84px; y: 356px; width: 84px; height: 68px; label: "+"; dark: root.night; text_size: 36px; clicked => { root.margin_up(); } }

            // Row: 段距
            Rectangle { x: 36px; y: 515px; width: parent.width - 72px; height: 2px; background: root.night ? #888888 : #666666; }
            // Row: 字距
            Text { font-family: "Noto Sans SC"; letter-spacing: 1px; x: 36px; y: 516px; width: 300px; height: 84px; text: "字距"; font-size: 32px; font-weight: 700; color: root.night ? #ffffff : #000000; vertical-alignment: center; }
            ReaderButton { x: parent.width - 36px - 366px; y: 524px; width: 84px; height: 68px; label: "−"; dark: root.night; text_size: 36px; clicked => { root.spacing_down(); } }
            Text { font-family: "Noto Sans SC"; letter-spacing: 1px; x: parent.width - 36px - 268px; y: 516px; width: 170px; height: 84px; text: Math.round(root.extra_spacing / 1px) + " px"; font-size: 30px; font-weight: 700; color: root.night ? #ffffff : #000000; horizontal-alignment: center; vertical-alignment: center; }
            ReaderButton { x: parent.width - 36px - 84px; y: 524px; width: 84px; height: 68px; label: "+"; dark: root.night; text_size: 36px; clicked => { root.spacing_up(); } }
            Rectangle { x: 36px; y: 599px; width: parent.width - 72px; height: 2px; background: root.night ? #888888 : #666666; }

            // Row: 加粗
            Text { font-family: "Noto Sans SC"; letter-spacing: 1px; x: 36px; y: 600px; width: 300px; height: 84px; text: "加粗"; font-size: 32px; font-weight: 700; color: root.night ? #ffffff : #000000; vertical-alignment: center; }
            ReaderButton { x: parent.width - 36px - 366px; y: 608px; width: 84px; height: 68px; label: "−"; dark: root.night; text_size: 36px; clicked => { root.bold_down(); } }
            Text { font-family: "Noto Sans SC"; letter-spacing: 1px; x: parent.width - 36px - 268px; y: 600px; width: 170px; height: 84px; text: root.font_bold_level == 0 ? "关闭" : (root.font_bold_level == 1 ? "加粗" : "特粗"); font-size: 30px; font-weight: 700; color: root.night ? #ffffff : #000000; horizontal-alignment: center; vertical-alignment: center; }
            ReaderButton { x: parent.width - 36px - 84px; y: 608px; width: 84px; height: 68px; label: "+"; dark: root.night; text_size: 36px; clicked => { root.bold_up(); } }
            Rectangle { x: 36px; y: 683px; width: parent.width - 72px; height: 2px; background: root.night ? #888888 : #666666; }

            Text { font-family: "Noto Sans SC"; x: 36px; y: 432px; width: 300px; height: 84px; text: "段距"; font-size: 32px; font-weight: 700; color: root.night ? #ffffff : #000000; vertical-alignment: center; }
            ReaderButton { x: parent.width - 36px - 366px; y: 440px; width: 84px; height: 68px; label: "−"; dark: root.night; text_size: 36px; clicked => { root.paragraph_down(); } }
            Text { font-family: "Noto Sans SC"; x: parent.width - 36px - 268px; y: 432px; width: 170px; height: 84px; text: Math.round(root.paragraph_gap / 1px) + " px"; font-size: 30px; font-weight: 700; color: root.night ? #ffffff : #000000; horizontal-alignment: center; vertical-alignment: center; }
            ReaderButton { x: parent.width - 36px - 84px; y: 440px; width: 84px; height: 68px; label: "+"; dark: root.night; text_size: 36px; clicked => { root.paragraph_up(); } }

            // Toggles: 两端对齐/左对齐, 首行缩进, 横屏旋转, 夜间
            ReaderButton {
                x: 36px; y: 702px; width: root.toggle_w; height: 72px;
                label: root.justify_text ? "两端对齐" : "左对齐"; dark: root.night; filled: root.justify_text; text_size: 28px;
                clicked => { root.toggle_justify(); }
            }
            ReaderButton {
                x: 48px + root.toggle_w; y: 702px; width: root.toggle_w; height: 72px;
                label: "首行缩进"; dark: root.night; filled: root.indent_text; text_size: 28px;
                clicked => { root.toggle_indent(); }
            }
            ReaderButton {
                x: 60px + root.toggle_w * 2; y: 702px; width: root.toggle_w; height: 72px;
                label: "横屏旋转"; dark: root.night; filled: root.allow_landscape; text_size: 28px;
                clicked => { root.toggle_landscape_rotation(); }
            }
            ReaderButton {
                x: 72px + root.toggle_w * 3; y: 702px; width: root.toggle_w; height: 72px;
                label: "夜间"; dark: root.night; filled: root.night; text_size: 28px;
                clicked => { root.toggle_night(); }
            }

            // Brightness ± (目录 lives solely in the top bar now)
            ReaderButton {
                x: 36px; y: 788px; width: root.bright_w; height: 74px;
                label: "亮度 −"; dark: root.night; text_size: 30px;
                clicked => { root.brightness_down(); }
            }
            ReaderButton {
                x: 50px + root.bright_w; y: 788px; width: root.bright_w; height: 74px;
                label: "亮度 +"; dark: root.night; text_size: 30px;
                clicked => { root.brightness_up(); }
            }
        }

                // ---- reading font picker ----
        if root.font_menu_open : Rectangle {
            x: 0px; y: 0px; width: 100%; height: 100%; background: #00000066;
            TouchArea { clicked => { } }
            Rectangle {
                x: 0px; y: root.height - 430px; width: 100%; height: 430px;
                background: root.night ? #000000 : #ffffff;
                border-radius: 22px;
                Rectangle { x: 0px; y: 0px; width: 100%; height: 2px; background: root.night ? #ffffff : #000000; }
                Rectangle { x: (parent.width - 64px) / 2; y: 16px; width: 64px; height: 6px; border-radius: 3px; background: #999999; }
                Text { font-family: "Noto Sans SC"; letter-spacing: 1px; x: 36px; y: 30px; height: 56px; text: "选择字体"; font-size: 38px; font-weight: 700; color: root.night ? #ffffff : #000000; vertical-alignment: center; }
                ReaderAction { x: parent.width - 36px - 104px; y: 26px; width: 104px; height: 64px; label: "取消"; dark: root.night; text_size: 29px; clicked => { root.close_font_menu(); } }
                ReaderButton { x: 36px; y: 98px; width: parent.width - 72px; height: 94px; label: (root.reader_font_key == "hei" ? "● " : "") + "思源黑体 · Noto Sans SC"; dark: root.night; filled: root.reader_font_key == "hei"; text_size: 34px; clicked => { root.select_font("hei"); } }
                ReaderButton { x: 36px; y: 204px; width: parent.width - 72px; height: 94px; label: (root.reader_font_key == "fangsong" ? "● " : "") + "仿宋 · 朱雀仿宋"; dark: root.night; filled: root.reader_font_key == "fangsong"; text_size: 34px; clicked => { root.select_font("fangsong"); } }
                Text { font-family: "Noto Sans SC"; letter-spacing: 1px; x: 36px; y: 318px; width: parent.width - 72px; height: 56px; text: "切换后按当前阅读进度重新分页；设置保存在设备本地。"; font-size: 25px; color: root.night ? #cccccc : #333333; vertical-alignment: center; overflow: elide; }
            }
        }

// ---- bottom page controls when chrome is visible and the sheet is closed ----
        if root.chrome_visible && !root.menu_open : Rectangle {
            x: 0px; y: root.height - 124px; width: 100%; height: 124px;
            background: root.night ? #000000 : #ffffff;
            Rectangle { x: 0px; y: 0px; width: 100%; height: 2px; background: root.night ? #ffffff : #000000; }
            ReaderAction {
                x: 28px; y: 28px; width: 176px; height: 68px;
                label: "‹ 上一页"; dark: root.night; text_size: 29px;
                clicked => { root.prev_page(); }
            }
            Text { font-family: "Noto Sans SC";
                x: 220px; y: 0px; width: parent.width - 440px; height: 124px;
                text: root.paginating ? "正在分页…" : "第 " + root.page + " / " + root.page_count + " 页 · " + root.progress_percent + "%";
                font-size: 26px; font-weight: 700; color: root.night ? #ffffff : #222222;
                horizontal-alignment: center; vertical-alignment: center;
            }
            ReaderAction {
                x: parent.width - 28px - 176px; y: 28px; width: 176px; height: 68px;
                label: "下一页 ›"; dark: root.night; text_size: 29px;
                clicked => { root.next_page(); }
            }
        }

        // ---- table of contents overlay ----
        if root.toc_open : Rectangle {
            x: 0px; y: 0px; width: 100%; height: 100%; background: #00000055;
            TouchArea { clicked => { } }
        }
        if root.toc_open : Rectangle {
            x: 36px;
            y: root.width > root.height ? 112px : 152px;
            width: root.width - 72px;
            height: root.width > root.height ? root.height - 124px : root.height - 304px;
            border-width: 2px; border-radius: 16px;
            border-color: root.night ? #ffffff : #000000;
            background: root.night ? #000000 : #ffffff;
            VerticalLayout {
                padding: root.width > root.height ? 18px : 28px;
                spacing: root.width > root.height ? 8px : 12px;
                alignment: start;
                HorizontalLayout {
                    spacing: 10px;
                    vertical-stretch: 0;
                    horizontal-stretch: 1;
                    Text { font-family: "Noto Sans SC"; text: "目录"; font-size: root.width > root.height ? 34px : 42px; font-weight: 700; color: root.night ? #ffffff : #000000; horizontal-stretch: 1; vertical-alignment: center; }
                    Text { font-family: "Noto Sans SC"; text: root.toc_page_label; width: 260px; font-size: root.width > root.height ? 22px : 26px; color: root.night ? #cccccc : #333333; horizontal-alignment: right; vertical-alignment: center; }
                }
                for title[idx] in root.toc_titles : ReaderButton {
                    label: title;
                    dark: root.night;
                    text_size: root.width > root.height ? 29px : 33px;
                    height: root.width > root.height ? 72px : 92px;
                    horizontal-stretch: 1;
                    clicked => { root.jump_toc(idx); }
                }
                Rectangle { vertical-stretch: 1; background: transparent; }
                HorizontalLayout {
                    spacing: 10px;
                    vertical-stretch: 0;
                    horizontal-stretch: 1;
                    ReaderButton { label: "上一页"; dark: root.night; text_size: root.width > root.height ? 27px : 31px; height: root.width > root.height ? 72px : 84px; horizontal-stretch: 1; clicked => { root.toc_prev(); } }
                    ReaderButton { label: "下一页"; dark: root.night; text_size: root.width > root.height ? 27px : 31px; height: root.width > root.height ? 72px : 84px; horizontal-stretch: 1; clicked => { root.toc_next(); } }
                    ReaderButton { label: "关闭目录"; dark: root.night; text_size: root.width > root.height ? 27px : 31px; height: root.width > root.height ? 72px : 84px; horizontal-stretch: 1; filled: true; clicked => { root.close_toc(); } }
                }
            }
        }

        // ---- opening splash ----
        if root.loading : Rectangle {
            x: 0px; y: 0px; width: 100%; height: 100%;
            background: root.night ? #000000 : #ffffff;
            TouchArea { clicked => { } }
            Text { font-family: "Noto Sans SC"; x: 0px; y: 390px; width: 100%; height: 72px; text: "正在打开"; font-size: 52px; font-weight: 700; color: root.night ? #ffffff : #000000; horizontal-alignment: center; vertical-alignment: center; }
            Text { font-family: "Noto Sans SC"; x: 80px; y: 486px; width: parent.width - 160px; height: 42px; text: root.load_file; font-size: 28px; color: root.night ? #cccccc : #444444; horizontal-alignment: center; vertical-alignment: center; overflow: elide; }
            Rectangle {
                x: 116px; y: 574px; width: parent.width - 232px; height: 34px;
                border-width: 2px; border-radius: 9px; border-color: root.night ? #ffffff : #000000; background: transparent;
                Rectangle { x: 4px; y: 4px; width: (parent.width - 8px) * root.load_fraction; height: parent.height - 8px; border-radius: 4px; background: root.night ? #ffffff : #000000; }
            }
            Text { font-family: "Noto Sans SC"; x: 0px; y: 642px; width: 100%; height: 44px; text: root.load_message + "  " + root.load_percent + "%"; font-size: 30px; font-weight: 700; color: root.night ? #ffffff : #000000; horizontal-alignment: center; vertical-alignment: center; }
        }

        // ---- idle / sleep cover ----
        if root.sleep_mode : Rectangle {
            x: 0px; y: 0px; width: 100%; height: 100%; background: #000000;
            if root.sleep_has_cover : Image { width: 100%; height: 100%; source: root.sleep_cover; image-fit: contain; }
            if !root.sleep_has_cover : VerticalLayout {
                padding-left: 96px; padding-right: 96px; spacing: 30px; alignment: center;
                Text { font-family: "Noto Sans SC"; text: root.sleep_title; font-size: 58px; font-weight: 700; color: #ffffff; horizontal-alignment: center; wrap: word-wrap; }
                Text { font-family: "Noto Sans SC"; text: "轻触屏幕继续阅读"; font-size: 28px; color: #bbbbbb; horizontal-alignment: center; }
            }
            TouchArea { clicked => { root.wake_from_sleep(); } }
        }
    }
}
