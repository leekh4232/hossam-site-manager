// 관리 창의 동작. 관리자 대신 정해 둔 답을 주는 서버를 띄우고 화면 없이(offscreen) 돌림
#include "gui.h"
#include "gui_apache.h"
#include "gui_certs.h"
#include "gui_mcp.h"
#include "theme.h"

#include <QApplication>
#include <QCheckBox>
#include <QComboBox>
#include <QDesktopServices>
#include <QDropEvent>
#include <QFile>
#include <QJsonDocument>
#include <QLabel>
#include <QMenu>
#include <QMenuBar>
#include <QMessageBox>
#include <QMimeData>
#include <QPlainTextEdit>
#include <QScrollArea>
#include <QScrollBar>
#include <QTabWidget>
#include <QTcpServer>
#include <QTcpSocket>
#include <QTemporaryDir>
#include <QTest>
#include <QTimer>

namespace {
class Fake : public QTcpServer {
public:
    QHash<QString, QJsonValue> answers;
    QHash<QString, QString> errors;  // 거절할 명령과 까닭
    QHash<QString, int> delays;      // 답을 늦출 시간(ms). 음수면 답하지 않음
    QHash<QString, int> statuses;
    bool cut = false;                // 답의 본문을 보내지 않고 끊음
    QList<QPair<QString, QJsonObject>> calls;

    Fake() {
        listen(QHostAddress::LocalHost);
        connect(this, &QTcpServer::newConnection, this, [this] {
            QTcpSocket *sock = nextPendingConnection();
            auto raw = std::make_shared<QByteArray>();
            connect(sock, &QTcpSocket::readyRead, this, [this, sock, raw] {
                *raw += sock->readAll();
                int end = raw->indexOf("\r\n\r\n");
                if (end < 0)
                    return;
                QByteArray head = raw->left(end);
                int at = head.indexOf("Content-Length: ") + 16;
                if (raw->size() - end - 4 < head.mid(at, head.indexOf("\r\n", at) - at).toInt())
                    return;
                QString name = head.mid(6, head.indexOf(' ', 6) - 6);
                calls << qMakePair(name, QJsonDocument::fromJson(raw->mid(end + 4)).object());
                int wait = delays.value(name);
                if (wait >= 0)
                    QTimer::singleShot(wait, sock, [this, sock, name] { reply(sock, name); });
            });
            connect(sock, &QTcpSocket::disconnected, sock, &QObject::deleteLater);
        });
    }

    int count(const QString &name) const {
        return int(std::count_if(calls.begin(), calls.end(), [&](const auto &c) { return c.first == name; }));
    }

private:
    void reply(QTcpSocket *sock, const QString &name) {
        QJsonObject o = errors.contains(name) ? QJsonObject{{"error", errors[name]}} : answers.value(name).toObject();
        int status = statuses.value(name, errors.contains(name) ? 400 : 200);
        QByteArray body = QJsonDocument(o).toJson(QJsonDocument::Compact);
        sock->write("HTTP/1.1 " + QByteArray::number(status) + " X\r\nContent-Length: " + QByteArray::number(body.size()) + "\r\n\r\n" + (cut ? QByteArray() : body));
        sock->disconnectFromHost();
    }
};

QJsonObject site(const QString &id, const QString &state) {
    return {{"id", id}, {"kind", "static"}, {"dir", "/tmp"}, {"port", 8080}, {"state", state}, {"url", "http://127.0.0.1:8080/"}};
}

QPushButton *find(QWidget *in, const QString &text) {
    for (QPushButton *b : in->findChildren<QPushButton *>()) {
        if (b->text() == text && b->isVisibleTo(in))
            return b;
    }
    return nullptr;
}

QLineEdit *edit(QWidget *in, const QString &title) {
    for (QLineEdit *e : in->findChildren<QLineEdit *>()) {
        if (e->accessibleName() == title)
            return e;
    }
    return nullptr;
}

// 다음에 뜨는 확인 창의 글을 적어 두고 그 단추를 누름
std::shared_ptr<QString> answerNext(QObject *owner, QMessageBox::StandardButton with) {
    auto text = std::make_shared<QString>();
    auto *timer = new QTimer(owner);
    QObject::connect(timer, &QTimer::timeout, owner, [text, timer, with] {
        if (auto *box = qobject_cast<QMessageBox *>(QApplication::activeModalWidget())) {
            *text = box->text();
            timer->stop();
            QPushButton *b = qobject_cast<QPushButton *>(box->button(with));
            b ? b->click() : box->accept();
        }
    });
    timer->start(20);
    return text;
}

// 다음에 뜨는 모달 창에 할 일. 하고 나면 창을 닫음
std::shared_ptr<bool> withDialog(QObject *owner, std::function<bool(QDialog *)> look) {
    auto seen = std::make_shared<bool>(false);
    auto *timer = new QTimer(owner);
    QObject::connect(timer, &QTimer::timeout, owner, [seen, timer, look] {
        auto *d = qobject_cast<QDialog *>(QApplication::activeModalWidget());
        if (d && look(d)) {
            timer->stop();
            *seen = true;
            d->reject();
        }
    });
    timer->start(20);
    return seen;
}

bool shows(QWidget *in, const QString &text) {
    for (QLabel *l : in->findChildren<QLabel *>()) {
        if (l->text().contains(text))
            return true;
    }
    return false;
}

const Release RELEASE{"9.9.9", "새 기능", "https://example.invalid/x.zip", 1, "0"};
}

class WindowTests : public QObject {
    Q_OBJECT

    QTemporaryDir data;
    std::unique_ptr<Fake> fake;
    QStringList links;  // 브라우저 대신 받은 주소

    QJsonObject apache(bool running, const QString &serverName = "localhost") {
        return {{"found", true}, {"running", running}, {"version", "2.4"}, {"backup", "/b"}, {"conf", "/c"},
                {"settings", QJsonObject{{"serverName", serverName}, {"listen", QJsonArray{"80"}}, {"documentRoot", "/www"},
                                         {"directoryIndex", "index.html"}, {"serverAdmin", ""}, {"htaccess", false}, {"indexes", false}}},
                {"modules", QJsonArray{QJsonObject{{"name", "rewrite_module"}, {"on", false}}, QJsonObject{{"name", "ssl_module"}, {"on", true}}}},
                {"php", QJsonObject{{"found", false}, {"problem", "PHP 없음"}}}};
    }

public Q_SLOTS:
    void opened(const QUrl &url) { links << url.toString(); }

private Q_SLOTS:
    void initTestCase() {
        qputenv("HSM_DATA_DIR", data.path().toUtf8());
        qputenv("HSM_EXE", "/no/hsm");
        theme::apply(*qApp);
    }

    void init() {
        fake = std::make_unique<Fake>();
        fake->answers["list"] = QJsonObject{{"sites", QJsonArray{site("blog", "running")}}};
        fake->answers["ping"] = QJsonObject{};
        QFile f(data.filePath("config.json"));
        QVERIFY(f.open(QIODevice::WriteOnly));
        f.write(QJsonDocument(QJsonObject{{"port", fake->serverPort()}}).toJson());
    }

    // 윈도우 메모장이 저장한 설정(S24)
    void config_with_bom_is_read() {
        QFile f(data.filePath("config.json"));
        QVERIFY(f.open(QIODevice::ReadWrite));
        QByteArray text = f.readAll();
        f.seek(0);
        f.write("\xEF\xBB\xBF" + text);
        f.close();
        bool up = false;
        inBackground(this, [] { return Backend::isUp(); }, [&up](bool b) { up = b; }, [](const QString &) {});
        QTRY_VERIFY_WITH_TIMEOUT(up, 10000);
    }

    // 관리자가 끝나면서 답이 끊기면 꺼진 것으로 봄
    void cut_answer_means_manager_is_down() {
        fake->cut = true;
        bool up = true;
        QString why;
        inBackground(this, [] { return Backend::isUp(); }, [&up](bool b) { up = b; }, [&why](const QString &e) { why = e; });
        QTRY_VERIFY_WITH_TIMEOUT(!up || !why.isEmpty(), 10000);
        QCOMPARE(why, QString());
    }

    void installing_ignores_close() {
        fake->answers["update_job"] = QJsonObject{{"running", false}, {"ok", true}, {"path", "/tmp/x.zip"}};
        fake->delays["update_install"] = 700;
        UpdateDialog d(nullptr, RELEASE, "/Applications/X.app", "1.0.0");
        QVERIFY(d.note->text().contains("다시 열어"));
        d.show();
        d.go->click();
        QTRY_COMPARE(fake->count("update_install"), 1);
        QTest::keyClick(&d, Qt::Key_Escape);
        d.close();
        QVERIFY(d.isVisible());
        QTRY_COMPARE(d.result(), int(QDialog::Accepted));
        QCOMPARE(fake->count("update_cancel"), 0);
    }

    void failed_install_can_be_closed() {
        fake->answers["update_job"] = QJsonObject{{"running", false}, {"ok", true}, {"path", "/tmp/x.zip"}};
        fake->errors["update_install"] = "바꿀 수 없음";
        UpdateDialog d(nullptr, RELEASE, "/Applications/X.app", "1.0.0");
        d.show();
        d.go->click();
        QTRY_COMPARE(d.note->text(), QString("바꿀 수 없음"));
        d.close();
        QVERIFY(!d.isVisible());
    }

    void early_cancel_stops_download() {
        fake->delays["update_download"] = 400;
        {
            UpdateDialog d(nullptr, RELEASE, "/Applications/X.app", "1.0.0");
            d.show();
            d.go->click();
            QTRY_COMPARE(fake->count("update_download"), 1);
            d.reject();
        }
        // 받기가 시작된 뒤에 닿은 취소가 있어야 함
        QTRY_VERIFY(fake->count("update_cancel") >= 2);
        QCOMPARE(fake->calls.last().first, QString("update_cancel"));
    }

    void slow_answer_is_not_called_off() {
        fake->delays["restart"] = -1;
        QString text;
        inBackground(this, [] { return Backend::post("restart", {}, 1); }, [](const QJsonValue &) {}, [&text](const QString &m) { text = m; });
        QTRY_VERIFY(!text.isEmpty());
        QVERIFY2(text.contains("1초 안에 답하지"), qPrintable(text));
        fake->statuses["restart"] = 401;
        fake->delays["restart"] = 0;
        text.clear();
        inBackground(this, [] { return Backend::post("restart", {}, 5); }, [](const QJsonValue &) {}, [&text](const QString &m) { text = m; });
        QTRY_VERIFY(!text.isEmpty());
        QVERIFY2(text.contains("다른 포트를 적고"), qPrintable(text));
    }

    void busy_buttons_stay_off_and_focus_returns() {
        fake->delays["stop"] = 1500;
        Window w;
        w.show();
        QTRY_VERIFY(find(&w, "중지"));
        QPushButton *stop = find(&w, "중지");
        stop->setFocus();
        stop->click();
        fake->answers["list"] = QJsonObject{{"sites", QJsonArray{site("blog", "running"), site("shop", "running")}}};
        w.refresh();
        QTRY_COMPARE(w.findChildren<SiteCard *>().size(), 2);
        QTRY_COMPARE(fake->count("stop"), 1);
        for (SiteCard *c : w.findChildren<SiteCard *>()) {
            for (QPushButton *b : c->actions)
                QVERIFY(!b->isEnabled());
        }
        fake->answers["list"] = QJsonObject{{"sites", QJsonArray{site("blog", "stopped"), site("shop", "running")}}};
        QTRY_VERIFY_WITH_TIMEOUT(find(&w, "시작") && find(&w, "시작")->isEnabled(), 6000);
        QCOMPARE(w.focusWidget(), find(&w, "시작"));
    }

    void failed_apache_restart_shows_real_state_and_keeps_typing() {
        fake->answers["apache"] = apache(true);
        ApacheDialog d(nullptr);
        d.show();
        QTRY_COMPARE(d.tabs->count(), 4);
        QLineEdit *name = edit(&d, "서버 이름");
        name->setText("적던 이름");
        fake->errors["apache_control"] = "시작하지 못함";
        fake->answers["apache"] = apache(false);
        find(&d, "재시작")->click();
        QTRY_VERIFY(find(&d, "시작"));
        QCOMPARE(edit(&d, "서버 이름")->text(), QString("적던 이름"));
        QVERIFY(!find(&d, "중지"));
        // 거절된 모듈은 원래대로 돌아가고 적던 값은 남음
        fake->errors["apache_module"] = "다른 설정이 쓰는 모듈";
        d.tabs->setCurrentIndex(1);
        edit(d.tabs->widget(1), "찾기")->setText("ssl");
        auto module = [&d](const QString &t) -> QCheckBox * {
            for (QCheckBox *c : d.tabs->widget(1)->findChildren<QCheckBox *>()) {
                if (c->text() == t)
                    return c;
            }
            return nullptr;
        };
        module("ssl")->click();
        QTRY_VERIFY(d.tabs->isEnabled() && module("ssl")->isChecked());
        QCOMPARE(edit(d.tabs->widget(1), "찾기")->text(), QString("ssl"));
        QCOMPARE(d.tabs->currentIndex(), 1);
        QCOMPARE(edit(&d, "서버 이름")->text(), QString("적던 이름"));
        // 적던 값이 있으면 묻고 닫음
        auto asked = answerNext(&d, QMessageBox::No);
        d.close();
        QVERIFY(asked->contains("저장하지"));
        QVERIFY(d.isVisible());
    }

    void alias_missing_from_hosts_is_told() {
        fake->answers["host_check"] = QJsonObject{{"opens", false}};
        VhostDialog d(nullptr, QJsonObject{{"id", "1"}, {"name", "a.localhost"}, {"root", "/www"}, {"port", 80}, {"aliases", QJsonArray{"b.test", "*.c.test"}}});
        d.show();
        auto asked = answerNext(this, QMessageBox::No);
        find(&d, "저장")->click();
        QTRY_VERIFY(!asked->isEmpty());
        QVERIFY2(asked->contains("b.test") && !asked->contains("c.test"), qPrintable(*asked));
    }

    void focus_is_visible() {
        QWidget w;
        auto *lay = new QVBoxLayout(&w);
        QPushButton *plain = button("하나", [] {}), *primary = button("둘", [] {}, "primary");
        auto *check = new QCheckBox("셋");
        for (QWidget *x : {static_cast<QWidget *>(plain), static_cast<QWidget *>(primary), static_cast<QWidget *>(check)})
            lay->addWidget(x);
        w.show();
        w.activateWindow();
        for (QWidget *x : {static_cast<QWidget *>(plain), static_cast<QWidget *>(primary), static_cast<QWidget *>(check)}) {
            x->clearFocus();
            QImage off = x->grab().toImage();
            QSize size = x->sizeHint();
            x->setFocus();
            QTRY_VERIFY(x->hasFocus());
            QVERIFY(x->grab().toImage() != off);
            QCOMPARE(x->sizeHint(), size);  // 초점을 옮길 때 자리가 움직이지 않음
        }
    }

    void narrow_window_shows_everything() {
        EditDialog d(nullptr, std::nullopt);
        d.show();
        d.useTls->setChecked(true);
        d.more->setChecked(true);
        QTest::qWait(50);
        d.resize(1, 400);
        QTest::qWait(50);
        auto *scroll = d.findChild<QScrollArea *>();
        QVERIFY2(scroll->widget()->minimumSizeHint().width() <= scroll->viewport()->width(),
                 qPrintable(QString("%1 > %2").arg(scroll->widget()->minimumSizeHint().width()).arg(scroll->viewport()->width())));
    }

    void long_host_name_keeps_buttons_inside() {
        QString host = QString("a").repeated(60) + "." + QString("b").repeated(40) + ".test";
        fake->answers["list"] = QJsonObject{{"sites", QJsonArray{}}, {"apache", QJsonObject{{"running", true}, {"vhosts", QJsonArray{QJsonObject{
            {"id", "1"}, {"name", host}, {"port", 80}, {"root", "/www"}, {"url", "http://" + host + "/"}, {"managed", true}}}}}}};
        Window w;
        w.show();
        QTRY_COMPARE(w.findChildren<VhostCard *>().size(), 1);
        QTest::qWait(50);
        auto *scroll = w.findChild<QScrollArea *>();
        QCOMPARE(scroll->horizontalScrollBar()->maximum(), 0);
        QVERIFY(w.findChild<VhostCard *>()->findChild<QLabel *>("name")->toolTip().contains(host));
    }

    void closing_edited_form_asks() {
        {
            EditDialog d(nullptr, std::nullopt, QJsonObject{{"dir", "/tmp/web"}});
            d.show();
            d.close();
            QVERIFY(!d.isVisible());  // 바꾼 것이 없으면 묻지 않음
        }
        EditDialog d(nullptr, std::nullopt);
        d.show();
        d.id->setText("blog");
        auto asked = answerNext(this, QMessageBox::No);
        QTest::keyClick(&d, Qt::Key_Escape);
        QVERIFY(asked->contains("저장하지"));
        QVERIFY(d.isVisible());
        answerNext(this, QMessageBox::Yes);
        QTest::keyClick(&d, Qt::Key_Escape);
        QVERIFY(!d.isVisible());
    }

    void log_follows_and_finds() {
        fake->answers["logs"] = QJsonObject{{"text", "하나 beta\n둘\n셋 beta\n넷"}};
        QJsonObject flask = site("blog", "running");
        flask["kind"] = "flask";
        LogDialog d(nullptr, flask);
        d.show();
        QTRY_COMPARE(d.view->blockCount(), 4);
        d.word->setText("beta");
        QTest::keyClick(d.word, Qt::Key_Return);
        QCOMPARE(d.view->textCursor().blockNumber(), 2);  // 최근 기록부터
        find(&d, "이전")->click();
        QCOMPARE(d.view->textCursor().blockNumber(), 0);
        find(&d, "다음")->click();
        QCOMPARE(d.view->textCursor().blockNumber(), 2);
        find(&d, "다음")->click();
        QCOMPARE(d.view->textCursor().blockNumber(), 0);  // 끝에 닿으면 처음부터
        d.word->setText("없는 글자");
        find(&d, "이전")->click();
        QVERIFY(!d.missing->text().isEmpty());
        fake->answers["logs"] = QJsonObject{{"text", "둘\n셋 beta\n넷\n다섯"}};
        QTRY_COMPARE(d.view->blockCount(), 5);
        fake->answers["logs"] = QJsonObject{{"text", "GET / 200"}};
        d.kind->setCurrentIndex(1);
        QTRY_COMPARE(d.view->toPlainText(), QString("GET / 200"));
        QCOMPARE(fake->calls.last().second["kind"].toString(), QString("access"));
    }

    void share_shows_both_addresses() {
        QString sha = QStringList(32, "AB").join(":");
        fake->answers["share"] = QJsonObject{{"url", "https://192.168.0.5:8443/"}, {"ca", QJsonObject{{"url", "http://192.168.0.5:8080/ca.crt"}, {"sha256", sha}}}};
        Window w;
        w.show();
        QTRY_VERIFY(find(&w, "QR 코드"));
        auto seen = withDialog(&w, [&](QDialog *d) {
            int pictures = 0;
            for (QLabel *l : d->findChildren<QLabel *>())
                pictures += !l->pixmap().isNull();
            return pictures == 2 && shows(d, "https://192.168.0.5:8443/") && shows(d, "/ca.crt") && shows(d, sha.left(48));
        });
        find(&w, "QR 코드")->click();
        QTRY_VERIFY(*seen);
        fake->errors["share"] = "다른 기기 접속을 켜야 함";
        find(&w, "QR 코드")->click();
        QTRY_COMPARE(w.note->text(), QString("다른 기기 접속을 켜야 함"));
    }

    void dropped_folder_opens_form() {
        fake->answers["detect"] = QJsonObject{{"dir", data.path()}, {"id", "dropped"}, {"kind", "static"}};
        Window w;
        w.show();
        QTRY_VERIFY(w.add->isEnabled());
        auto drop = [&w](const QList<QUrl> &urls) {
            QMimeData mime;
            mime.setUrls(urls);
            QDragEnterEvent enter(QPointF(50, 50), Qt::CopyAction, &mime, Qt::LeftButton, Qt::NoModifier);
            enter.setAccepted(false);
            QApplication::sendEvent(&w, &enter);
            QDropEvent event(QPointF(50, 50), Qt::CopyAction, &mime, Qt::LeftButton, Qt::NoModifier);
            QApplication::sendEvent(&w, &event);
            return enter.isAccepted();
        };
        QVERIFY(!drop({QUrl::fromLocalFile(data.filePath("config.json"))}));  // 파일은 받지 않음
        auto seen = withDialog(&w, [](QDialog *d) {
            auto *e = dynamic_cast<EditDialog *>(d);
            return e && e->id->text() == "dropped";
        });
        QVERIFY(drop({QUrl::fromLocalFile(data.path())}));
        QTRY_VERIFY(*seen);
        QCOMPARE(fake->count("detect"), 1);
    }

    void other_apps_and_claude_are_called() {
        QJsonObject broken = site("blog", "error");
        broken["message"] = "멈춤";
        fake->answers["list"] = QJsonObject{{"sites", QJsonArray{broken}}, {"apps", QJsonObject{{"claude", true}, {"chatgpt", false}}}};
        Window w;
        w.show();
        QTRY_VERIFY(find(&w, "ChatGPT로 열기") && !find(&w, "ChatGPT로 열기")->isEnabled());
        find(&w, "VS Code로 열기")->click();
        find(&w, "Claude Desktop으로 열기")->click();
        find(&w, "Claude에게 맡기기")->click();
        QTRY_VERIFY(fake->count("open_vscode") == 1 && fake->count("open_app") == 1 && fake->count("open_claude") == 1);
        for (const auto &c : fake->calls) {
            if (c.first.startsWith("open_"))
                QCOMPARE(c.second["dir"].toString(), QString("/tmp"));
        }
    }

    void address_and_help_go_to_browser() {
        for (const char *scheme : {"http", "https"})
            QDesktopServices::setUrlHandler(scheme, this, "opened");
        Window w;
        w.show();
        QLabel *address = nullptr;
        QTRY_VERIFY((address = [&w]() -> QLabel * {
            for (QLabel *l : w.findChildren<QLabel *>())
                if (l->isVisible() && l->openExternalLinks())
                    return l;
            return nullptr;
        }()));
        QTest::mouseClick(address, Qt::LeftButton, Qt::NoModifier, QPoint(address->sizeHint().width() - 15, address->height() / 2));
        w.menuBar()->actions().first()->menu()->actions().first()->trigger();
        for (const char *scheme : {"http", "https"})
            QDesktopServices::unsetUrlHandler(scheme);
        QCOMPARE(links.size(), 2);
        QVERIFY(links[0].startsWith("http://") && links[0].contains(":8080"));
        QVERIFY(links[1].endsWith("/manual.html"));
    }

    void failed_update_check_offers_release_page() {
        fake->errors["update_check"] = "목록 파일을 받지 못함";
        QDesktopServices::setUrlHandler("https", this, "opened");
        links.clear();
        Window w;
        w.show();
        auto seen = withDialog(&w, [](QDialog *d) {
            auto *page = find(d, "릴리스 페이지 열기");
            const bool ok = page && shows(d, "목록 파일을 받지 못함");
            if (page)
                page->click();
            return ok;
        });
        w.checkUpdate(true);
        QTRY_VERIFY(*seen);
        QTRY_COMPARE(links.size(), 1);
        QDesktopServices::unsetUrlHandler("https");
        QVERIFY(links[0].endsWith("/releases/latest"));
    }

    void quit_all_asks_and_tells_failure() {
        Window w;
        w.show();
        QTRY_VERIFY(find(&w, "중지"));
        auto asked = answerNext(&w, QMessageBox::No);
        find(&w, "모두 끄고 닫기")->click();
        QVERIFY(asked->contains("모든 사이트"));
        QVERIFY(w.isEnabled());
        answerNext(&w, QMessageBox::Yes);
        find(&w, "모두 끄고 닫기")->click();  // 시험에는 hsm 이 없어 실패함
        QTRY_VERIFY(w.isEnabled() && !w.note->text().isEmpty());
        QVERIFY(w.isVisible());
    }

    void autostart_failure_returns_checkbox() {
        fake->answers["autostart_state"] = QJsonObject{{"enabled", false}};
        Window w;
        w.show();
        QTRY_VERIFY(find(&w, "중지"));
        w.autoStart->click();
        QTRY_VERIFY(!w.note->text().isEmpty());
        QTRY_VERIFY(w.autoStart->isEnabled() && !w.autoStart->isChecked());
    }

    void mcp_registers_and_tells_failure() {
        QJsonArray command{"/x/hsm", "mcp"};
        auto target = [](const QString &key, const QString &label, const QJsonValue &current) {
            return QJsonObject{{"key", key}, {"label", label}, {"exe", "/bin/" + key}, {"current", current}};
        };
        fake->answers["mcp_targets"] = QJsonObject{{"command", command}, {"targets", QJsonArray{target("claude", "Claude Code", {}), target("codex", "Codex", QJsonArray{"old"})}}};
        fake->answers["mcp_register"] = QJsonObject{{"errors", QJsonArray{"Codex: 쓰지 못함"}}};
        McpDialog d(nullptr);
        d.show();
        QTRY_VERIFY(d.go->isEnabled());
        auto asked = answerNext(&d, QMessageBox::Yes);
        d.go->click();
        QVERIFY(asked->contains("Codex: old"));
        QTRY_VERIFY(d.result->text().contains("Claude Code: 등록함") && d.result->text().contains("Codex: 실패"));
        QCOMPARE(fake->count("mcp_register"), 1);
    }

    void certificates_dialog_applies_and_shares() {
        fake->answers["certs"] = QJsonObject{{"cas", QJsonArray{QJsonObject{{"name", "ca"}, {"cert", "/c/ca.crt"}, {"expires", "2030-01-01"}, {"trust", "no"}}}},
                                             {"certs", QJsonArray{QJsonObject{{"name", "web"}, {"cert", "/c/web.crt"}, {"expires", "2030-01-01"}, {"daysLeft", 500}}}}};
        fake->answers["share"] = QJsonObject{{"url", "https://192.168.0.5:8443/"}};
        CertsDialog d(nullptr);
        d.show();
        QTRY_VERIFY(shows(&d, "500일 남음"));
        for (const auto &[text, name] : {std::pair<QString, QString>{"신뢰 등록", "ca_trust"}, {"적용", "cert_apply"}}) {
            QPushButton *b = nullptr;
            QTRY_VERIFY((b = find(&d, text)) && b->isEnabled());
            b->click();
            QTRY_COMPARE(fake->count(name), 1);
        }
        auto seen = withDialog(&d, [](QDialog *x) { return shows(x, "https://192.168.0.5:8443/"); });
        QPushButton *qr = nullptr;
        for (QPushButton *b : d.findChildren<QPushButton *>()) {
            if (b->text().contains("QR"))
                qr = b;
        }
        QVERIFY(qr);
        QTRY_VERIFY(qr->isEnabled());
        qr->click();
        QTRY_VERIFY(*seen);
    }

    void cleanup() { fake.reset(); }
};

QTEST_MAIN(WindowTests)
#include "test_window.moc"
