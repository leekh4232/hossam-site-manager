// C++ 창을 격리한 관리자에 실제로 붙여 차례대로 눌러 보는 도구. 각 단계의 화면을 그림 파일로 남김
// QT_QPA_PLATFORM=offscreen HOME=<임시> HSM_DATA_DIR=<임시> HSM_EXE=<hsm> hsm-window-live <사이트 폴더> <그림 폴더>
// 관리자를 켜고(hsm manager start) 사이트를 더하고 고치고 지운 뒤 관리자를 끔(hsm manager stop)
#include "backend.h"
#include "gui.h"
#include "gui_apache.h"
#include "theme.h"

#include <QApplication>
#include <QCheckBox>
#include <QComboBox>
#include <QDir>
#include <QElapsedTimer>
#include <QPlainTextEdit>
#include <QThread>
#include <QTimer>
#include <cstdio>

static int failures = 0;

static void say(const QString &step, bool ok, const QString &detail = QString()) {
    std::printf("%s %s%s\n", ok ? "통과" : "실패", step.toUtf8().constData(), detail.isEmpty() ? "" : (" · " + detail).toUtf8().constData());
    std::fflush(stdout);
    failures += !ok;
}

static bool waitFor(const std::function<bool()> &ok, int seconds) {
    QElapsedTimer t;
    t.start();
    while (!ok()) {
        if (t.elapsed() > seconds * 1000)
            return false;
        QApplication::processEvents(QEventLoop::AllEvents, 100);
        QThread::msleep(20);
    }
    return true;
}

static QStringList cardNames(Window &w) {
    QStringList out;
    for (SiteCard *c : w.findChildren<SiteCard *>()) {
        if (c->isVisible())
            for (QLabel *l : c->findChildren<QLabel *>())
                if (l->objectName() == "name")
                    out << l->text();
    }
    return out;
}

int main(int argc, char *argv[]) {
    QApplication app(argc, argv);
    QString folder = argv[1];
    QDir out(argv[2]);
    QDir().mkpath(out.path());
    theme::apply(app);
    auto shot = [&](const QString &name, QWidget *w) { w->grab().save(out.filePath(name + ".png")); };

    Window win;
    win.show();
    bool up = waitFor([&] { return win.add->isEnabled(); }, 40);
    say("관리자 켜기(hsm manager start)와 목록", up);
    if (!up)
        return 1;
    waitFor([&] { return !win.findChildren<QLabel *>().isEmpty(); }, 5);
    shot("1-started", &win);

    // 사이트 추가: 대화상자를 띄운 채로 값을 채우고 저장을 누름
    QTimer::singleShot(300, [&] {
        auto *d = dynamic_cast<EditDialog *>(QApplication::activeModalWidget());
        if (!d)
            return say("사이트 추가 창 열림", false);
        d->id->setText("live-site");
        d->dir->setText(folder);
        d->port->setText("4598");
        shot("2-add-dialog", d);
        d->save->click();
    });
    win.edit(std::nullopt);
    bool added = waitFor([&] { return cardNames(win).contains("live-site"); }, 20);
    say("사이트 추가(add)", added, cardNames(win).join(","));
    shot("3-added", &win);

    // 설정 열기(get) → 환경 변수 차례 확인 없이 값만 보고 닫음
    bool gotDialog = false;
    QTimer::singleShot(1500, [&] {
        auto *d = dynamic_cast<EditDialog *>(QApplication::activeModalWidget());
        gotDialog = d && d->dir->text().endsWith(QDir(folder).dirName()) && d->port->text() == "4598";
        if (d && !gotDialog)
            say("설정 값", false, d->dir->text() + " " + d->port->text());
        if (d) {
            shot("4-edit-dialog", d);
            d->lan->setChecked(true);
            d->save->click();
        }
    });
    QJsonObject site{{"id", "live-site"}};
    win.edit(site);
    waitFor([&] { return gotDialog; }, 5);
    bool lan = false;
    inBackground(&win, [] { return Backend::post("get", {{"id", "live-site"}}).toObject(); }, [&](const QJsonObject &o) { lan = o["lan"].toBool(); },
                 [](const QString &) {});
    waitFor([&] { return lan; }, 10);
    say("설정 열기(get)와 저장(update)", gotDialog && lan);

    // 로그 창(logs)
    LogDialog log(&win, QJsonObject{{"id", "live-site"}, {"kind", "static"}});
    bool logged = waitFor([&] { return !log.view->toPlainText().isEmpty(); }, 10);
    say("로그 창(logs)", logged, log.view->toPlainText().left(40));
    shot("5-log", &log);
    log.close();

    // 공유(share): 꺼진 사이트라 버튼이 없으므로 직접 부름
    bool shared = false;
    QTimer::singleShot(1500, [&] {
        if (auto *d = qobject_cast<QDialog *>(QApplication::activeModalWidget())) {
            shared = d->windowTitle() == "live-site 공유";
            shot("6-share", d);
            d->accept();
        }
    });
    win.share(site);
    waitFor([&] { return shared; }, 5);
    say("공유(share)", shared);

    // Apache 창(apache): 격리한 관리자는 Apache 를 찾지 못하게 해 둠
    {
        ApacheDialog d(&win);
        d.show();
        bool loaded = waitFor([&] { return d.tabs->isHidden(); }, 10);
        say("Apache 창(apache)", loaded);
        shot("7-apache", &d);
    }

    // 지우기(remove)
    win.act("start", site);  // 시작 요청이 관리자에 닿는지만 봄(Caddy 를 받지 못하면 실패 글이 나옴)
    waitFor([&] { return false; }, 3);
    shot("8-start", &win);
    bool removed = false;
    inBackground(&win, [] { return Backend::post("remove", {{"id", "live-site"}}); }, [&](const QJsonValue &) { removed = true; },
                 [&](const QString &m) { say("지우기(remove)", false, m); });
    waitFor([&] { return removed; }, 30);
    win.refresh();
    waitFor([&] { return !cardNames(win).contains("live-site"); }, 10);
    say("지우기(remove)", removed && !cardNames(win).contains("live-site"));

    // 새 경로는 Python 관리자에 없으므로 실패 글이 사용자 글로 오는지 봄
    QString unknown;
    inBackground(&win, [] { return Backend::autostartEnabled(); }, [&](bool) { unknown = "답함"; }, [&](const QString &m) { unknown = m; });
    waitFor([&] { return !unknown.isEmpty(); }, 10);
    say("새 경로 autostart_state(아직 없음)", !unknown.isEmpty(), unknown);

    // 관리자 끄기(hsm manager stop)
    bool down = false;
    inBackground(&win, [] { Backend::shutDown(); return Backend::isUp(); }, [&](bool still) { down = !still; },
                 [&](const QString &m) { say("관리자 끄기", false, m); });
    waitFor([&] { return down; }, 40);
    say("관리자 끄기(hsm manager stop)", down);
    std::printf("실패 %d\n", failures);
    return failures ? 1 : 0;
}
