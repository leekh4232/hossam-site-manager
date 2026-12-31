#include "theme.h"

#include "backend.h"

#include <QApplication>
#include <QDir>
#include <QHash>
#include <QPainter>
#include <QPalette>
#include <QPixmap>
#include <QRegularExpression>
#include <QStyleHints>

namespace {
using Colors = QHash<QString, QString>;

const Colors DARK = {{"bg", "#14161b"}, {"surface", "#1c1f26"}, {"field", "#171a20"}, {"raised", "#262a33"}, {"hover", "#2a2f3a"},
                     {"border", "#2e333e"}, {"text", "#e7e9ee"}, {"muted", "#8b93a1"}, {"accent", "#5b8def"},
                     {"accent_hover", "#6f9cf5"}, {"selection", "#27375a"}, {"danger", "#ef5b55"}};
const Colors LIGHT = {{"bg", "#f3f4f7"}, {"surface", "#ffffff"}, {"field", "#fafbfc"}, {"raised", "#f1f3f6"}, {"hover", "#e9ecf1"},
                      {"border", "#dde1e8"}, {"text", "#1c2230"}, {"muted", "#6a7381"}, {"accent", "#3b6fe0"},
                      {"accent_hover", "#2f61cf"}, {"selection", "#dce7fc"}, {"danger", "#d6403b"}};

const char *const QSS =
#include "qss.inc"
    ;

// Python 의 str.format 과 같게 {이름} 을 바꾸고 {{ }} 를 중괄호 하나로 만듦
QString format(const QString &text, const Colors &c) {
    QString out;
    out.reserve(text.size() + 512);
    for (int i = 0; i < text.size(); ++i) {
        QChar ch = text[i];
        if (ch == '{' && i + 1 < text.size() && text[i + 1] == '{') {
            out += '{';
            ++i;
        } else if (ch == '}' && i + 1 < text.size() && text[i + 1] == '}') {
            out += '}';
            ++i;
        } else if (ch == '{') {
            int end = text.indexOf('}', i);
            out += c.value(text.mid(i + 1, end - i - 1));
            i = end;
        } else {
            out += ch;
        }
    }
    return out;
}

bool isDark() {
    return QGuiApplication::styleHints()->colorScheme() != Qt::ColorScheme::Light;
}

// 체크 상자 안에 넣을 흰 체크 표시. 스타일시트는 그림 파일만 받으므로 한 번 그려 저장해 둠
QString checkIcon() {
    QString path = Backend::dataDir() + "/run/check.png";
    if (!QFileInfo::exists(path)) {
        QPixmap pix(30, 30);
        pix.fill(Qt::transparent);
        QPainter painter(&pix);
        painter.setRenderHint(QPainter::Antialiasing);
        painter.setPen(QPen(QColor("#ffffff"), 4, Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin));
        const QPointF points[] = {QPointF(7, 16), QPointF(13, 21), QPointF(23, 9)};
        painter.drawPolyline(points, 3);
        painter.end();
        QDir().mkpath(QFileInfo(path).path());
        pix.save(path);
    }
    return QDir::fromNativeSeparators(path);
}
}

namespace theme {
void restyle(QApplication &app, bool dark) {
    Colors c = dark ? DARK : LIGHT;
    c["check"] = checkIcon();
#ifdef Q_OS_MACOS
    // 맥의 기본 글꼴은 굵게 해도 한글만 가늘게 나옴. 한글과 영문을 한 글꼴로 써서 굵기를 맞춤
    c["title_font"] = "font-family: \"Apple SD Gothic Neo\";";
#endif
    QPalette pal;
    const std::pair<QPalette::ColorRole, const char *> roles[] = {
        {QPalette::Window, "bg"}, {QPalette::Base, "field"}, {QPalette::AlternateBase, "raised"},
        {QPalette::Button, "raised"}, {QPalette::Text, "text"}, {QPalette::WindowText, "text"},
        {QPalette::ButtonText, "text"}, {QPalette::ToolTipBase, "raised"},
        {QPalette::ToolTipText, "text"}, {QPalette::PlaceholderText, "muted"},
        {QPalette::Highlight, "accent"}, {QPalette::Link, "accent"}};
    for (const auto &[role, key] : roles)
        pal.setColor(role, QColor(c[key]));
    pal.setColor(QPalette::HighlightedText, QColor("#ffffff"));
    for (QPalette::ColorRole role : {QPalette::Text, QPalette::WindowText, QPalette::ButtonText})
        pal.setColor(QPalette::Disabled, role, QColor(c["muted"]));
    app.setPalette(pal);
    app.setStyleSheet(format(QString::fromUtf8(QSS), c));
}

void apply(QApplication &app) {
    app.setStyle("Fusion");
    restyle(app, isDark());
    QObject::connect(QGuiApplication::styleHints(), &QStyleHints::colorSchemeChanged, &app,
                     [&app](Qt::ColorScheme) { restyle(app, isDark()); });
}
}
