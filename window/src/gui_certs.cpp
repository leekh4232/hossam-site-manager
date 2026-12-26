#include "gui_certs.h"

#include "backend.h"
#include "gui.h"

#include <QCheckBox>
#include <QComboBox>
#include <QDir>
#include <QFileInfo>
#include <QMessageBox>
#include <QPlainTextEdit>
#include <QScrollArea>

QString certLine(const QJsonObject &c) {
    QStringList hosts;
    for (const QJsonValue &h : c["hosts"].toArray())
        hosts << h.toString();
    return QStringLiteral("%1 · %2까지 · %3").arg(c["name"].toString(), c["expires"].toString(), hosts.join(", "));
}

namespace {
const int LAN = Qt::UserRole + 1;  // 사이트 목록의 칸에 다른 기기 접속 상태를 담는 자리

void clear(QVBoxLayout *box) {
    while (QLayoutItem *item = box->takeAt(0)) {
        if (QWidget *w = item->widget()) {
            w->hide();
            w->deleteLater();
        }
        delete item;
    }
}

// CA 만들기·가져오기, 인증서 발급의 입력 창
class CertForm : public Form {
public:
    CertForm(QWidget *parent, const QString &command, const QJsonObject &data) : Form(parent), command(command) {
        setMinimumWidth(560);
        form = new QVBoxLayout(this);
        form->setContentsMargins(24, 20, 24, 18);
        form->setSpacing(12);
        QString action = "만들기";
        if (command == "ca_add") {
            setWindowTitle("이미 있는 CA 가져오기");
            action = "가져오기";
            cert = text();
            key = text();
            form->addWidget(field("CA 인증서 파일", picker(cert)));
            form->addWidget(field("CA 키 파일", picker(key), "PEM 형식, 암호 없는 키. 파일은 복사하거나 고치지 않고 위치만 기억합니다."));
        } else {
            bool isIssue = command == "cert_issue";
            setWindowTitle(isIssue ? "인증서 발급" : "CA 만들기");
            if (isIssue) {
                action = "발급";
                ca = new QComboBox;
                for (const QJsonValue &v : data["cas"].toArray()) {
                    if (!v["problem"].isString())
                        ca->addItem(v["name"].toString(), v["cert"].toString());
                }
                form->addWidget(field("서명할 CA", ca));
            }
            name = text(QJsonValue(), isIssue ? "class-manager" : "my-ca");
            form->addWidget(field("이름", name, "이 이름으로 인증서(.crt)와 키(.key) 파일을 만듭니다. 같은 이름의 파일이 있으면 덮어쓰지 않습니다."));
            // 바로 앞에 쓴 폴더를 미리 채움
            QJsonArray before = data["certs"].toArray();
            if (before.isEmpty())
                before = data["cas"].toArray();
            dir = text(before.isEmpty() ? QString() : QDir::toNativeSeparators(QFileInfo(before.last()["cert"].toString()).absolutePath()));
            form->addWidget(field("저장 폴더", picker(dir, true)));
            if (isIssue)
                addHosts(data);
        }
        fail = colored("", RED);
        form->addWidget(fail);
        save = button(action, [this] { send(); }, "primary");
        save->setDefault(true);
        form->addLayout(row({button("취소", [this] { reject(); }), save}, 0));
    }

protected:
    void showEvent(QShowEvent *event) override {
        Form::showEvent(event);
        fit();
    }

private:
    void fit() {
        // 창의 기본 최소 높이는 줄바꿈한 글을 한 줄로 세어 입력 칸이 눌림
        setMinimumHeight(layout()->totalHeightForWidth(minimumWidth()));
    }

    void addHosts(const QJsonObject &data) {
        QStringList lines;
        for (const QJsonValue &h : data["hosts"].toArray())
            lines << h.toString();
        hosts = new QPlainTextEdit(lines.join("\n"));
        hosts->setFixedHeight(110);
        form->addWidget(field("접속할 이름과 IP", hosts, "한 줄에 하나씩. 192.168.0.1~254 처럼 대역도 적을 수 있습니다."));
        QString range = data["range"].toString();
        if (!range.isEmpty()) {
            auto *all = new QCheckBox(QStringLiteral("지금 공유기 대역 모두 넣기(%1). 이 컴퓨터의 IP가 바뀌어도 그대로 씁니다.").arg(range));
            connect(all, &QCheckBox::toggled, this, [this, range](bool on) {
                QStringList now = hosts->toPlainText().split('\n', Qt::SkipEmptyParts);
                now.removeAll(range);
                if (on)
                    now << range;
                hosts->setPlainText(now.join("\n"));
            });
            form->addWidget(all);
        }
        days = number(data["maxDays"]);
        form->addWidget(field("유효 기간(일)", days, QStringLiteral("macOS가 더 긴 인증서를 거부하므로 %1일까지").arg(str(data["maxDays"]))));
    }

    void send() {
        QJsonObject args;
        if (cert) {
            args = {{"cert", cert->text()}, {"key", key->text()}};
        } else {
            args = {{"name", name->text()}, {"dir", dir->text()}};
        }
        if (hosts) {
            args["ca"] = ca->currentData().toString();
            args["hosts"] = QJsonArray::fromStringList(hosts->toPlainText().split('\n'));
            args["days"] = days->text().isEmpty() ? QJsonValue() : QJsonValue(days->text().toInt());
        }
        save->setEnabled(false);
        QString name = command;
        inBackground(this, [name, args] { return Backend::post(name, args); }, [this](const QJsonValue &) { accept(); },
                     [this](const QString &m) {
                         save->setEnabled(true);
                         fail->setText(m);
                         fit();
                     });
    }

    QString command;
    QLineEdit *cert = nullptr, *key = nullptr, *name = nullptr, *dir = nullptr, *days = nullptr;
    QComboBox *ca = nullptr;
    QPlainTextEdit *hosts = nullptr;
    QLabel *fail;
    QPushButton *save;
};
}

CertsDialog::CertsDialog(QWidget *parent) : Form(parent) {
    setWindowTitle("인증서");
    resize(700, 680);
    form = new QVBoxLayout;
    form->setContentsMargins(24, 20, 24, 12);
    form->setSpacing(14);
    form->addWidget(label("브라우저 경고 없이 HTTPS로 열기", "title"));
    form->addWidget(label("1번부터 차례로 하면 이 컴퓨터와 갤럭시 탭에서 보안 경고 없이 열립니다.", "muted", true));

    QVBoxLayout *box = step("1. CA 만들기", "CA는 인증서에 서명하는 뿌리 인증서입니다. 한 번만 만듭니다. 두 컴퓨터에서 같은 CA를 쓰려면 "
                                            "CA 인증서와 키 파일을 다른 컴퓨터로 복사한 뒤 그곳에서 「이미 있는 CA 가져오기」를 누릅니다.");
    box->addLayout(cas = new QVBoxLayout);
    box->addLayout(row({button("CA 만들기", [this] { add("ca_create"); }), button("이미 있는 CA 가져오기", [this] { add("ca_add"); }), label()}, 2));

    box = step("2. 인증서 발급", "사이트에 쓸 인증서를 CA로 서명해 만듭니다. 접속할 IP가 들어 있어야 경고가 뜨지 않습니다.");
    box->addLayout(certs = new QVBoxLayout);
    issue = button("인증서 발급", [this] { add("cert_issue"); });
    box->addLayout(row({issue, label()}, 1));

    box = step("3. 이 컴퓨터가 CA를 신뢰하게 등록", "이 컴퓨터의 브라우저에서 경고를 없앱니다. 현재 사용자에게만 등록하며, 운영체제가 암호나 확인을 물으면 답합니다. "
                                                     "끝나면 브라우저를 완전히 껐다가 다시 엽니다. 다른 컴퓨터의 브라우저로도 접속하면 그 컴퓨터에서도 등록해야 합니다.");
    box->addLayout(trust = new QVBoxLayout);

    box = step("4. 사이트에 적용", "고른 사이트의 HTTPS를 이 인증서로 바꿉니다. 사이트의 「설정」에서도 고를 수 있습니다.");
    site = new QComboBox;
    cert = new QComboBox;
    for (QComboBox *c : {site, cert})
        c->setSizeAdjustPolicy(QComboBox::AdjustToMinimumContentsLengthWithIcon);
    box->addWidget(field("사이트", site));
    box->addWidget(field("인증서", cert));
    lan = new QCheckBox("다른 기기 접속도 켜기(갤럭시 탭에서 열려면 필요함)");
    box->addWidget(lan);
    connect(site, &QComboBox::activated, this, [this] { syncLan(); });
    apply = button("적용", [this] {
        QJsonObject args{{"id", site->currentData().toString()}, {"cert", cert->currentData().toString()}};
        if (lan->isChecked())
            args["lan"] = true;  // 켜기만 하고 끄지 않음
        request("cert_apply", args, QStringLiteral("%1 사이트에 적용했습니다.").arg(site->currentText()));
    }, "primary");
    box->addLayout(row({apply, label()}, 1));

    box = step("5. 갤럭시 탭에 CA 설치", "4번에서 고른 사이트의 QR 코드 두 개가 나옵니다. 첫 번째로 CA 인증서를 받은 뒤 태블릿의 설정에서 「CA 인증서」를 검색해 "
                                         "받은 파일을 설치하고, 두 번째로 사이트를 엽니다. QR 코드로는 공개 인증서만 나가고 키는 나가지 않습니다.");
    qr = button("QR 코드", [this] { share(); });
    box->addLayout(row({qr, label()}, 1));
    form->addStretch();

    inner = new QWidget;
    inner->setLayout(form);
    auto *scroll = new QScrollArea;
    scroll->setWidget(inner);
    scroll->setWidgetResizable(true);
    scroll->setFrameShape(QFrame::NoFrame);
    scroll->setHorizontalScrollBarPolicy(Qt::ScrollBarAlwaysOff);
    note = colored("", GRAY);
    auto *foot = new QHBoxLayout;
    foot->setContentsMargins(24, 8, 24, 18);
    foot->addWidget(note, 1);
    foot->addWidget(button("닫기", [this] { accept(); }));
    auto *lay = new QVBoxLayout(this);
    lay->setContentsMargins(0, 0, 0, 0);
    lay->addWidget(scroll);
    lay->addLayout(foot);
    fill({});
    load();
}

QVBoxLayout *CertsDialog::step(const QString &title, const QString &help) {
    auto *card = new QFrame;
    card->setObjectName("card");
    auto *box = new QVBoxLayout(card);
    box->setContentsMargins(18, 14, 18, 14);
    box->setSpacing(10);
    box->addWidget(label(title, "name"));
    box->addWidget(label(help, "muted", true));
    form->addWidget(card);
    return box;
}

QWidget *CertsDialog::entry(const QJsonObject &e, const QString &text, QPushButton *action) {
    auto *w = new QWidget;
    auto *lay = new QHBoxLayout(w);
    lay->setContentsMargins(0, 0, 0, 0);
    bool bad = e["problem"].isString();
    QLabel *t = colored(bad ? QStringLiteral("%1 · %2").arg(e["name"].toString(), e["problem"].toString()) : text, bad ? RED : GRAY);
    t->setToolTip(e["cert"].toString());
    lay->addWidget(t, 1);
    lay->addWidget(action);
    return w;
}

void CertsDialog::say(const QString &message, const QString &color) {
    note->setStyleSheet(QStringLiteral("color: %1;").arg(color));
    note->setText(message);
}

void CertsDialog::load() {
    inBackground(this, [] {
        return Found{Backend::post("certs").toObject(), Backend::post("list").toObject()["sites"].toArray()};
    }, [this](const Found &f) { fill(f); }, [this](const QString &m) { say(m, RED); });
}

void CertsDialog::fill(const Found &found) {
    data = found.certs;
    for (QVBoxLayout *box : {cas, certs, trust})
        clear(box);
    bool canIssue = false;
    for (const QJsonValue &v : data["cas"].toArray()) {
        QJsonObject e = v.toObject();
        cas->addWidget(entry(e, QStringLiteral("%1 · %2까지\n%3").arg(e["name"].toString(), e["expires"].toString(), e["cert"].toString()),
                             button("목록에서 빼기", [this, e] { forget(e); })));
        if (!e["trust"].isString())
            continue;
        canIssue = canIssue || !e["problem"].isString();
        QString state = e["trust"].toString(), name = e["name"].toString();
        bool on = state != "no";
        QPushButton *b = button(on ? "신뢰 해제" : "신뢰 등록", [this, e, on, name] {
            say("운영체제의 확인을 기다리는 중입니다.", GRAY);
            request("ca_trust", {{"ca", e["cert"]}, {"on", !on}}, QStringLiteral("%1 %2").arg(name, on ? "신뢰를 풀었습니다." : "신뢰를 등록했습니다."));
        }, on ? "" : "primary");
        b->setEnabled(state != "all");  // 컴퓨터 전체에 등록한 것은 관리자 권한이 있어야 풀 수 있음
        QString shown = state == "all" ? "이 컴퓨터 전체에서 신뢰함" : on ? "이 컴퓨터에서 신뢰함" : "아직 신뢰하지 않음";
        trust->addWidget(entry(e, QStringLiteral("%1 · %2").arg(name, shown), b));
    }
    QString siteNow = site->currentData().toString(), certNow = cert->currentData().toString();
    site->clear();
    cert->clear();
    for (const QJsonValue &v : data["certs"].toArray()) {
        QJsonObject e = v.toObject();
        QString text = QStringLiteral("%1(%2일 남음)").arg(certLine(e), str(e["daysLeft"]));
        if (e["missing"].isString())
            text += QStringLiteral("\n지금 이 컴퓨터의 IP %1 이 들어 있지 않음").arg(e["missing"].toString());
        certs->addWidget(entry(e, text, button("목록에서 빼기", [this, e] { forget(e); })));
        if (!e["problem"].isString())
            cert->addItem(certLine(e), e["cert"].toString());
    }
    for (const QJsonValue &v : found.sites) {
        site->addItem(v["id"].toString(), v["id"].toString());
        site->setItemData(site->count() - 1, v["lan"].toBool(), LAN);
    }
    site->setCurrentIndex(qMax(0, site->findData(siteNow)));
    syncLan();
    // 고른 것이 없으면 방금 발급한(맨 끝) 인증서
    int at = cert->findData(certNow);
    cert->setCurrentIndex(at < 0 ? cert->count() - 1 : at);
    issue->setEnabled(canIssue);
    apply->setEnabled(site->count() && cert->count());
    qr->setEnabled(site->count());
}

void CertsDialog::syncLan() {
    // 이 창은 접속을 켜기만 하고 끄지 않으므로, 이미 켠 사이트는 체크한 채로 막아 둠
    bool on = site->currentData(LAN).toBool();
    lan->setChecked(on);
    lan->setEnabled(!on);
}

void CertsDialog::request(const QString &name, const QJsonObject &args, const QString &done) {
    inner->setEnabled(false);
    auto finish = [this](const QString &message, const QString &color) {
        inner->setEnabled(true);
        say(message, color);
        load();
    };
    // ca_trust 는 사용자가 운영체제의 창에 답할 때까지 기다림
    inBackground(this, [name, args] { return Backend::post(name, args, 240); }, [finish, done](const QJsonValue &) { finish(done, GREEN); },
                 [finish](const QString &m) { finish(m, RED); });
}

void CertsDialog::add(const QString &command) {
    if (CertForm(this, command, data).exec()) {
        say("저장했습니다.", GREEN);
        if (command == "cert_issue")
            cert->setCurrentIndex(-1);  // 고른 것을 비워 fill 이 방금 발급한 인증서를 고르게 함
        load();
    }
}

void CertsDialog::forget(const QJsonObject &e) {
    QString ask = QStringLiteral("%1 을(를) 목록에서 뺄까요?\n파일과 사이트 설정, 신뢰 등록은 그대로 둡니다.").arg(e["name"].toString());
    if (QMessageBox::question(this, "목록에서 빼기", ask) == QMessageBox::Yes)
        request("cert_forget", {{"cert", e["cert"]}}, "목록에서 뺐습니다.");
}

void CertsDialog::share() {
    QString id = site->currentData().toString();
    inBackground(this, [id] { return Backend::post("share", {{"id", id}}).toObject(); },
                 [this, id](const QJsonObject &r) { ShareDialog(this, id, r).exec(); }, [this](const QString &m) { say(m, RED); });
}
