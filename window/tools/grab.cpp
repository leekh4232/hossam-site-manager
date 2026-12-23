// C++ 창의 화면을 그림 파일로 뜸. grab_python.py 와 같은 데이터, 같은 차례로 뜸
// QT_QPA_PLATFORM=offscreen HSM_DATA_DIR=<임시> hsm-window-grab <canned.json> <폴더> dark|light
#include "backend.h"
#include "gui.h"
#include "gui_apache.h"
#include "gui_feedback.h"
#include "gui_mcp.h"
#include "theme.h"

#include <QApplication>
#include <QCheckBox>
#include <QDir>
#include <QFile>
#include <QJsonDocument>
#include <QMessageBox>
#include <QTabWidget>
#include <QTimer>
#include <QTranslator>

int main(int argc, char *argv[]) {
    QApplication app(argc, argv);
    g_noBackground = true;
    QFile f(argv[1]);
    if (!f.open(QIODevice::ReadOnly))
        return 1;
    QJsonObject data = QJsonDocument::fromJson(f.readAll()).object();
    QDir out(argv[2]);
    QDir().mkpath(out.path());
    bool dark = QString(argv[3]) == "dark";
    app.setApplicationName(TITLE);
    QTranslator ko;
    if (ko.load(":/qtbase_ko.qm"))
        app.installTranslator(&ko);
    theme::apply(app);
    theme::restyle(app, dark);

    // 넷째 인자로 화면 이름을 주면 그 화면만 띄워 뜸(예: share)
    const QString only = argc > 4 ? QString(argv[4]) : QString();
    auto shot = [&](const QString &name, QWidget *w) {
        if (!only.isEmpty() && name != only)
            return;
        w->show();
        for (int i = 0; i < 5; ++i)
            app.processEvents();
        w->grab().save(out.filePath(name + ".png"));
        w->hide();
    };
    Window win;
    win.add->setEnabled(true);
    win.apache->setEnabled(true);
    shot("main-loading", &win);
    win.showSites(data["sites"].toArray(), data["hosts"]);
    shot("main", &win);
    win.showSites({}, QJsonValue());
    shot("main-empty", &win);
    {
        EditDialog d(&win, std::nullopt);
        shot("edit-new", &d);
    }
    {
        EditDialog d(&win, data["detail"].toObject());
        shot("edit-site", &d);
        d.more->setChecked(true);
        shot("edit-site-more", &d);
    }
    {
        LogDialog d(&win, data["sites"].toArray()[1].toObject());
        d.timer->stop();
        d.showText(data["log"].toString());
        shot("log", &d);
    }
    {
        ShareDialog d(&win, "web", data["share"].toObject());
        shot("share", &d);
    }
    {
        QJsonObject r = data["release"].toObject();
        UpdateDialog d(&win, Release{r["version"].toString(), r["notes"].toString(), r["url"].toString(), 0, ""}, "", VERSION);
        shot("update", &d);
    }
    {
        ApacheDialog d(&win);
        d.showData(data["apache"].toObject());
        for (int i = 0; i < 4; ++i) {
            d.tabs->setCurrentIndex(i);
            shot(QStringLiteral("apache-%1").arg(i), &d);
        }
    }
    {
        VhostDialog d(&win, std::nullopt);
        shot("vhost-new", &d);
    }
    {
        VhostDialog d(&win, data["vhost"].toObject());
        shot("vhost-edit", &d);
    }
    {
        McpDialog d(&win);
        QList<McpTarget> targets;
        for (const QJsonValue &v : data["mcp"].toArray()) {
            QJsonObject o = v.toObject();
            McpTarget t{o["key"].toString(), o["label"].toString(), o["exe"].toString(), std::nullopt, o["error"].toString()};
            if (o["current"].isArray()) {
                QStringList c;
                for (const QJsonValue &x : o["current"].toArray())
                    c << x.toString();
                t.current = c;
            }
            targets << t;
        }
        d.found(targets);
        shot("mcp", &d);
    }
    {
        FeedbackDialog d(&win);
        shot("feedback", &d);
    }
    {
        QMessageBox box(QMessageBox::Question, "모두 끄기", "관리자와 모든 사이트를 끌까요?\n창만 닫으면 사이트는 계속 열려 있습니다.",
                        QMessageBox::Yes | QMessageBox::No, &win);
        shot("question", &box);
    }
    return 0;
}
