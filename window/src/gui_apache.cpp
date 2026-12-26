#include "gui_apache.h"

#include "backend.h"
#include "gui.h"

#include <QCheckBox>
#include <QComboBox>
#include <QFontDatabase>
#include <QHash>
#include <QGridLayout>
#include <QMessageBox>
#include <QPlainTextEdit>
#include <QScrollArea>
#include <QScrollBar>
#include <QTabWidget>
#include <QTimer>

const QList<QPair<QString, QString>> POPULAR = {
    {"xdebug", "디버거"}, {"redis", "Redis 접속"}, {"apcu", "메모리 캐시"}, {"mongodb", "MongoDB 접속"}, {"pcov", "테스트 범위 측정"},
    {"imagick", "이미지 처리(ImageMagick 필요)"}, {"yaml", "YAML 읽기(libyaml 필요)"}, {"memcached", "Memcached 접속(libmemcached 필요)"},
    {"swoole", "비동기 서버"}};

// php_schema 를 못 받을 때(예전 관리자) 쓰는 값. hsm/php.py 의 SETTINGS 와 같음
const QList<PhpField> SETTINGS = {
    {"memory_limit", "메모리 한도", "128M", false}, {"upload_max_filesize", "올릴 파일 하나의 크기 한도", "2M", false},
    {"post_max_size", "한 번에 보내는 양의 한도", "8M", false}, {"max_execution_time", "실행 시간 한도(초)", "30", false},
    {"max_file_uploads", "한 번에 올릴 파일 수", "20", false}, {"max_input_vars", "입력 항목 수 한도", "1000", false},
    {"session.gc_maxlifetime", "세션 유지 시간(초)", "1440", false}, {"date.timezone", "시간대", "", false},
    {"display_errors", "화면에 오류 보이기", "On", true}, {"log_errors", "오류를 로그에 남기기", "On", true}};

namespace {
QStringList strings(const QJsonValue &v) {
    QStringList out;
    for (const QJsonValue &x : v.toArray())
        out << x.toString();
    return out;
}
}

VhostDialog::VhostDialog(QWidget *parent, const std::optional<QJsonObject> &given) : Form(parent), v(given) {
    QJsonObject o = given ? *given : QJsonObject();
    setWindowTitle(given ? QStringLiteral("%1 가상 호스트").arg(o["name"].toString()) : QStringLiteral("가상 호스트 추가"));
    resize(600, 560);
    form = new QVBoxLayout;
    form->setContentsMargins(24, 20, 24, 8);
    form->setSpacing(12);
    name = text(o.value("name"), "shop.localhost");
    port = number(o.contains("port") ? o.value("port") : QJsonValue(80));
    pair({field("도메인", name, "이름.localhost 는 다른 설정 없이 바로 열림"), field("포트", port, " ")});
    root = text(o.value("root"));
    form->addWidget(field("문서 폴더", picker(root, true)));
    aliases = text(strings(o.value("aliases")).join(" "), "www.shop.localhost");
    form->addWidget(field("함께 열 다른 도메인(선택)", aliases, "여러 개면 빈칸으로 나눔"));
    htaccess = new QCheckBox(".htaccess 사용");
    htaccess->setChecked(o.contains("htaccess") ? truthy(o["htaccess"]) : true);
    indexes = new QCheckBox("첫 페이지가 없으면 파일 목록 보이기");
    indexes->setChecked(truthy(o.value("indexes")));
    tls = new QCheckBox("HTTPS");
    tls->setChecked(truthy(o.value("cert")));
    for (QWidget *w : {static_cast<QWidget *>(htaccess), static_cast<QWidget *>(indexes), static_cast<QWidget *>(tls)})
        form->addWidget(w);
    cert = text(o.value("cert"));
    key = text(o.value("key"));
    QList<QWidget *> files = {field("인증서 파일", picker(cert)), field("키 파일", picker(key))};
    for (QWidget *w : files)
        form->addWidget(w);
    toggled(tls, files);
    if (given && !truthy(o["managed"]))
        form->addWidget(label(QStringLiteral("직접 만드신 설정 파일(%1)에서 이 항목들만 바꿉니다. 나머지 내용은 그대로 둡니다.").arg(o["file"].toString()),
                              "muted", true));
    fail = colored("", RED);
    form->addWidget(fail);
    form->addStretch();
    QPushButton *remove = button("삭제", [this] { doRemove(); }, "danger");
    remove->setVisible(!o.isEmpty());
    save = button("저장", [this] { doSave(); }, "primary");
    save->setDefault(true);
    QHBoxLayout *foot = row({remove, button("취소", [this] { reject(); }), save}, 1);
    foot->setContentsMargins(24, 8, 24, 18);
    auto *lay = new QVBoxLayout(this);
    lay->setContentsMargins(0, 0, 0, 0);
    lay->addWidget(scrolled(form));
    lay->addLayout(foot);
    watchChanges();
}

// 이 컴퓨터로 열리지 않는 이름들을 어떻게 할지 알림
static void tellHosts(QWidget *parent, const QStringList &names) {
    QString text = QStringLiteral("%1 은(는) 이 컴퓨터가 모르는 이름이라 주소를 열 수 없습니다.\n").arg(names.join(", "));
#ifdef Q_OS_WIN
    auto *box = new QMessageBox(QMessageBox::Information, "hosts 파일",
                                text + QStringLiteral("메모장을 관리자 권한으로 열고 C:\\Windows\\System32\\drivers\\etc\\hosts 파일의 끝에 아래 줄을 더해 저장해 주세요.\n\n127.0.0.1 %1").arg(names.join(" ")),
                                QMessageBox::Ok, parent);
    box->setTextInteractionFlags(Qt::TextSelectableByMouse);
    box->setAttribute(Qt::WA_DeleteOnClose);
    box->open();
#else
    text += "hosts 파일에 더해 이 컴퓨터로 열리게 할까요?\n관리자 비밀번호를 묻는 창이 뜹니다.";
    if (QMessageBox::question(parent, "hosts 파일", text) != QMessageBox::Yes)
        return;
    auto *window = qobject_cast<Window *>(parent);
    inBackground(parent, [names] { Backend::hostAdd(names); }, [] {}, [window](const QString &m) {
        if (window)
            window->say(m);
    });
#endif
}

QJsonObject VhostDialog::values() {
    QJsonArray names;
    for (const QString &a : aliases->text().split(QRegularExpression("\\s+"), Qt::SkipEmptyParts))
        names << a;
    QJsonObject out{{"name", name->text().trimmed()}, {"root", root->text().trimmed()},
                    {"port", port->text().isEmpty() ? 80 : port->text().toInt()}, {"aliases", names},
                    {"htaccess", htaccess->isChecked()}, {"indexes", indexes->isChecked()}};
    if (tls->isChecked()) {
        out["cert"] = cert->text().trimmed();
        out["key"] = key->text().trimmed();
    }
    if (v)
        out["id"] = (*v)["id"];
    return out;
}

void VhostDialog::failed(const QString &message) {
    save->setEnabled(true);
    fail->setText(message);
}

void VhostDialog::doSave() {
    QJsonObject vals = values();
    save->setEnabled(false);
    fail->setText("");
    auto work = [vals] {
        if (vals.contains("cert") && !(truthy(vals["cert"]) && truthy(vals["key"])))
            throw HsmError("HTTPS 는 인증서와 키가 모두 필요함");
        Backend::post("vhost", vals);
        QStringList unknown;
        for (const QString &host : QStringList(vals["name"].toString()) + strings(vals["aliases"])) {
            // hosts 파일에는 *.이름 을 적을 수 없음
            if (!host.startsWith('*') && !Backend::hostCheck(host))
                unknown << host;
        }
        return unknown;
    };
    auto done = [this](const QStringList &unknown) {
        QWidget *parent = parentWidget();
        accept();
        if (!unknown.isEmpty())
            tellHosts(parent, unknown);
    };
    inBackground(this, work, done, [this](const QString &m) { failed(m); });
}

void VhostDialog::doRemove() {
    auto ask = QMessageBox::question(this, "가상 호스트 삭제", QStringLiteral("%1 가상 호스트를 지울까요?\n문서 폴더는 그대로 둡니다.").arg((*v)["name"].toString()));
    if (ask == QMessageBox::Yes) {
        QJsonValue id = (*v)["id"];
        inBackground(this, [id] { return Backend::post("vhost_remove", {{"id", id}}); }, [this](const QJsonValue &) { accept(); },
                     [this](const QString &m) { failed(m); });
    }
}

ApacheDialog::ApacheDialog(QWidget *parent) : Form(parent) {
    setWindowTitle("Apache · PHP 설정");
    resize(860, 640);
    state = label("Apache 를 확인하는 중입니다.", "muted");
    state->setTextFormat(Qt::RichText);
    for (const auto &[k, t] : {std::pair<QString, QString>{"start", "시작"}, {"restart", "재시작"}, {"stop", "중지"}}) {
        QString action = k;
        controls << qMakePair(k, button(t, [this, action] { doIt("apache_control", {{"action", action}}); }));
    }
    note = colored("", RED);
    tabs = new QTabWidget;
    auto *lay = new QVBoxLayout(this);
    lay->setContentsMargins(24, 18, 24, 16);
    lay->setSpacing(12);
    QList<QWidget *> top{state};
    for (const auto &c : controls)
        top << c.second;
    lay->addLayout(row(top, 1));
    lay->addWidget(note);
    lay->addWidget(tabs, 1);
    foot = label("", "muted", true);
    QHBoxLayout *f = row({foot, button("닫기", [this] { reject(); })});
    f->setStretch(0, 1);
    lay->addLayout(f);
    timer = new QTimer(this);
    timer->setInterval(1000);
    connect(timer, &QTimer::timeout, this, [this] { poll(); });
    connect(this, &QDialog::finished, timer, &QTimer::stop);
    pages = {{"서버 설정", &ApacheDialog::server, {}, {}, true}, {"모듈", &ApacheDialog::modules, {}, {}, false},
             {"PHP 설정", &ApacheDialog::php, {}, {}, true}, {"PHP 확장", &ApacheDialog::extensions, {}, {}, false}};
    load();
}

void ApacheDialog::reject() {
    for (int i = 0; i < tabs->count(); ++i) {
        if (pages[i].edits && typed(tabs->widget(i)) != pages[i].before) {
            if (askDiscard(this))
                break;
            return;
        }
    }
    QDialog::reject();
}

void ApacheDialog::say(const QString &message) {
    note->setText(message);
    note->setVisible(!message.isEmpty());
}

void ApacheDialog::load(const QString &message) {
    bool needSchema = schema.isEmpty();
    using Loaded = std::pair<QJsonObject, QList<PhpField>>;
    inBackground(this, [needSchema]() -> Loaded {
        QJsonObject d = Backend::post("apache").toObject();
        QList<PhpField> s;
        if (needSchema) {
            try {
                s = Backend::phpSchema();
            } catch (const std::exception &) {
                s = SETTINGS;
            }
        }
        return {d, s};
    }, [this, message](const Loaded &l) {
        if (!l.second.isEmpty())
            schema = l.second;
        showData(l.first, message);
    }, [this](const QString &m) { done(m); });
}

void ApacheDialog::doIt(const QString &name, const QJsonObject &args) {
    // 바꾸는 동안에는 다시 누르지 못하게 함
    if (busy)
        return;
    busy = true;
    pressed = focusWidget();
    tabs->setEnabled(false);
    for (const auto &c : controls)
        c.second->setEnabled(false);
    say();
    // 실패해도 상태를 새로 읽음. 다시 시작하다 실패하면 Apache 가 꺼져 있음
    inBackground(this, [name, args] { return Backend::post(name, args); }, [this](const QJsonValue &) { load(); }, [this](const QString &m) {
        // 켜고 끄는 칸은 누른 대로 바뀌어 있으므로 실제 상태로 되돌림
        for (Page &p : pages) {
            if (!p.edits)
                p.shown = QJsonValue();
        }
        load(m);
    });
}

void ApacheDialog::done(const QString &message) {
    busy = false;
    tabs->setEnabled(true);
    say(message);
}

void ApacheDialog::showData(const QJsonObject &d, const QString &message) {
    done(message);
    tabs->setVisible(truthy(d.value("found")));
    if (!truthy(d.value("found"))) {
        for (const auto &c : controls)
            c.second->hide();
        state->setText("Apache 가 설치되어 있지 않습니다.");
        return say(message.isEmpty() ? d.value("problem").toString() : message);
    }
    bool on = d["running"].toBool();
    QJsonObject p = d["php"].toObject();
    state->setText(QStringLiteral("<b style='color:%1'>● %2</b>&nbsp;&nbsp;Apache %3")
                       .arg(on ? GREEN : GRAY, on ? QStringLiteral("실행 중") : QStringLiteral("중지됨"), escapeHtml(d["version"].toString())) +
                   (truthy(p.value("module")) && truthy(p["found"]) ? QStringLiteral("&nbsp;&nbsp;·&nbsp;&nbsp;PHP %1").arg(escapeHtml(p["version"].toString()))
                                                                    : QString()));
    for (const auto &c : controls) {
        c.second->setVisible((c.first == "start") != on);
        c.second->setEnabled(true);
    }
    if (truthy(d["problem"]) && message.isEmpty())
        say(QStringLiteral("지금 설정 파일에 문제가 있습니다.\n%1").arg(d["problem"].toString()));
    foot->setText(QStringLiteral("바꾸기 전의 설정 파일은 %1 에 보관합니다.").arg(d["backup"].toString()));
    const QJsonValue fresh[] = {
        QJsonObject{{"settings", d["settings"]}, {"conf", d["conf"]}},
        QJsonObject{{"modules", d["modules"]}},
        QJsonObject{{"modules", p["modules"]}, {"module", p["module"]}, {"found", p["found"]}, {"problem", p["problem"]},
                    {"ini", p["ini"]}, {"settings", p["settings"]}, {"writes", p["writes"]}},
        QJsonObject{{"extensions", p["extensions"]}, {"found", p["found"]}, {"problem", p["problem"]}},
    };
    data = d;
    for (int i = 0; i < pages.size(); ++i) {
        if (pages[i].shown != fresh[i])
            showPage(i, fresh[i]);
    }
    showJob(p["job"].toObject());
    if (p["job"].toObject()["running"].toBool())
        timer->start();
    if (pressed)
        pressed->setFocus();
}

void ApacheDialog::showPage(int i, const QJsonValue &fresh) {
    // 탭 하나를 새로 만듦. 밀어 둔 자리와 찾기·확장 이름 칸에 적던 글은 이어 줌
    int at = tabs->currentIndex(), scroll = 0;
    QHash<QString, QString> kept;
    if (tabs->count() > i) {
        auto *old = static_cast<QScrollArea *>(tabs->widget(i));
        scroll = old->verticalScrollBar()->value();
        for (QLineEdit *w : old->findChildren<QLineEdit *>()) {
            if (w->property(NOT_INPUT).toBool())
                kept[w->accessibleName()] = w->text();
        }
        tabs->removeTab(i);
        old->deleteLater();
    }
    form = new QVBoxLayout;
    form->setContentsMargins(0, 12, 8, 8);
    form->setSpacing(10);
    (this->*pages[i].make)(data);
    form->addStretch();
    QScrollArea *page = scrolled(form);
    for (QLineEdit *w : page->findChildren<QLineEdit *>()) {
        if (kept.contains(w->accessibleName()))
            w->setText(kept[w->accessibleName()]);
    }
    tabs->insertTab(i, page, pages[i].title);
    tabs->setCurrentIndex(qMax(at, 0));
    pages[i].shown = fresh;
    pages[i].before = typed(page);
    QTimer::singleShot(0, page, [page, scroll] { page->verticalScrollBar()->setValue(scroll); });
}

// ---- 서버 설정, 모듈

void ApacheDialog::server(const QJsonObject &d) {
    QJsonObject s = d["settings"].toObject();
    QLineEdit *serverName = text(s["serverName"], "localhost:80"), *listen = text(strings(s["listen"]).join(" "), "80");
    pair({field("서버 이름", serverName), field("여는 포트", listen, "여러 개면 빈칸으로 나눔. 이 컴퓨터에서만 열려면 127.0.0.1:80")});
    QLineEdit *root = text(s["documentRoot"]);
    form->addWidget(field("기본 문서 폴더", picker(root, true)));
    QLineEdit *index = text(s["directoryIndex"], "index.php index.html"), *admin = text(s["serverAdmin"]);
    pair({field("첫 페이지 파일", index, "앞에 적은 것부터 찾음"), field("관리자 메일", admin)});
    auto *htaccess = new QCheckBox("기본 문서 폴더에서 .htaccess 사용"), *indexes = new QCheckBox("첫 페이지가 없으면 파일 목록 보이기");
    htaccess->setChecked(truthy(s["htaccess"]));
    indexes->setChecked(truthy(s["indexes"]));
    form->addWidget(htaccess);
    form->addWidget(indexes);

    auto save = [this, s, serverName, listen, root, index, admin, htaccess, indexes] {
        QJsonArray ports;
        for (const QString &x : listen->text().split(QRegularExpression("\\s+"), Qt::SkipEmptyParts))
            ports << x;
        QJsonObject fresh{{"serverName", serverName->text().trimmed()}, {"listen", ports}, {"documentRoot", root->text().trimmed()},
                          {"directoryIndex", index->text().trimmed()}, {"serverAdmin", admin->text().trimmed()},
                          {"htaccess", htaccess->isChecked()}, {"indexes", indexes->isChecked()}};
        QJsonObject changed;
        for (auto it = fresh.begin(); it != fresh.end(); ++it) {
            QJsonValue old = s.value(it.key());
            if (it.key() == "documentRoot" && !truthy(old))
                old = "";
            if (it.value() != old)
                changed[it.key()] = it.value();
        }
        if (!changed.isEmpty())
            doIt("apache_settings", changed);
    };
    form->addLayout(row({button("저장하고 적용", save, "primary")}, 0));
    form->addWidget(label(QStringLiteral("설정 파일  %1").arg(d["conf"].toString()), "muted", true));
}

void ApacheDialog::switches(const QList<std::tuple<QString, bool, std::function<void(bool)>>> &items, int columns) {
    // 찾기 칸과 켜고 끄는 목록
    auto *find = new QLineEdit;
    find->setPlaceholderText("찾기");
    find->setAccessibleName("찾기");
    find->setProperty(NOT_INPUT, true);
    form->addWidget(find);
    auto *grid = new QGridLayout;
    QList<QCheckBox *> boxes;
    for (int i = 0; i < items.size(); ++i) {
        const auto &[t, on, go] = items[i];
        auto *c = new QCheckBox(t);
        c->setChecked(on);
        connect(c, &QCheckBox::toggled, c, go);  // 접근성 기능으로 바꾸면 clicked 가 오지 않음
        grid->addWidget(c, i / columns, i % columns);
        boxes << c;
    }
    connect(find, &QLineEdit::textChanged, find, [boxes](const QString &t) {
        for (QCheckBox *c : boxes)
            c->setVisible(c->text().toLower().contains(t.trimmed().toLower()));
    });
    form->addLayout(grid);
}

void ApacheDialog::modules(const QJsonObject &d) {
    form->addWidget(label("체크하면 모듈을 켜고 바로 적용합니다. 다른 설정이 쓰는 모듈이라 끌 수 없으면 원래대로 되돌립니다.", "muted", true));
    QList<QJsonObject> mods;
    for (const QJsonValue &m : d["modules"].toArray())
        mods << m.toObject();
    std::stable_sort(mods.begin(), mods.end(), [](const QJsonObject &a, const QJsonObject &b) { return a["name"].toString() < b["name"].toString(); });
    QList<std::tuple<QString, bool, std::function<void(bool)>>> items;
    for (const QJsonObject &m : mods) {
        QString n = m["name"].toString();
        QString shown = n.endsWith("_module") ? n.chopped(7) : n;
        items.append({shown, m["on"].toBool(), [this, n](bool on) { doIt("apache_module", {{"name", n}, {"on", on}}); }});
    }
    switches(items, 4);
}

// ---- PHP

bool ApacheDialog::phpProblem(const QJsonObject &p) {
    if (!truthy(p["found"]))
        form->addWidget(colored(p["problem"].toString(), ORANGE));
    return !truthy(p["found"]);
}

void ApacheDialog::php(const QJsonObject &d) {
    QJsonObject p = d["php"].toObject();
    QStringList mods = strings(p["modules"]);
    if (!mods.isEmpty()) {
        auto *pick = new QComboBox;
        for (const QString &m : mods)
            pick->addItem(m, m);
        pick->setCurrentIndex(qMax(pick->findData(p["module"].toString()), 0));
        bool has = truthy(p["module"]);
        QPushButton *go = button(has ? "바꾸기" : "연결", [this, pick] { doIt("php_connect", {{"module", pick->currentData().toString()}}); },
                                 has ? "" : "primary");
        auto *box = new QWidget;
        QHBoxLayout *lay = row({pick, go});
        lay->setContentsMargins(0, 0, 0, 0);
        lay->setStretch(0, 1);
        box->setLayout(lay);
        if (mods.size() > 1 || !has)
            form->addWidget(field("Apache 에 연결할 PHP", box));
        else
            delete box;
    }
    if (phpProblem(p))
        return;
    if (!truthy(p["ini"]))
        form->addWidget(label("Apache 가 읽는 php.ini 가 없어 기본값으로 움직입니다. 터미널의 php 와 설정이 다를 수 있습니다.", "muted", true));
    QJsonObject values = p["settings"].toObject();
    QList<QPair<QString, QWidget *>> fields;
    QList<QWidget *> cells;
    for (const PhpField &k : schema.isEmpty() ? SETTINGS : schema) {
        if (k.flag) {
            auto *w = new QCheckBox(k.label);
            w->setChecked(values[k.name].toString() == "On");
            fields << qMakePair(k.name, static_cast<QWidget *>(w));
        } else {
            QLineEdit *w = text(values[k.name], k.fallback.isEmpty() ? QStringLiteral("Asia/Seoul") : k.fallback);
            fields << qMakePair(k.name, static_cast<QWidget *>(w));
            cells << field(k.label, w);
        }
    }
    for (int i = 0; i < cells.size(); i += 2)
        pair(cells.mid(i, 2));
    for (const auto &f : fields) {
        if (auto *c = qobject_cast<QCheckBox *>(f.second))
            form->addWidget(c);
    }

    auto save = [this, fields, values] {
        QJsonObject changed;
        for (const auto &f : fields) {
            QString v = qobject_cast<QCheckBox *>(f.second) ? (qobject_cast<QCheckBox *>(f.second)->isChecked() ? "On" : "Off")
                                                             : qobject_cast<QLineEdit *>(f.second)->text().trimmed();
            if (QJsonValue(v) != values.value(f.first))
                changed[f.first] = v;
        }
        if (!changed.isEmpty())
            doIt("php_settings", changed);
    };
    form->addLayout(row({button("저장하고 적용", save, "primary")}, 0));
    form->addWidget(label(QStringLiteral("바꾼 값은 %1 에 적습니다.").arg(p["writes"].toString()), "muted", true));
}

void ApacheDialog::extensions(const QJsonObject &d) {
    QJsonObject p = d["php"].toObject();
    if (phpProblem(p))
        return;
    QSet<QString> have;
    for (const QJsonValue &x : p["extensions"].toArray())
        have << x["name"].toString();
    auto *pick = new QComboBox;
    pick->setEditable(true);
    for (const auto &[k, t] : POPULAR) {
        if (!have.contains(k))
            pick->addItem(QStringLiteral("%1  ·  %2").arg(k, t), k);
    }
    pick->setCurrentIndex(-1);
    pick->lineEdit()->setPlaceholderText("설치할 확장 이름. 예: redis");
    pick->lineEdit()->setAccessibleName("설치할 확장 이름");
    pick->lineEdit()->setProperty(NOT_INPUT, true);

    auto install = [this, pick] {
        QString name = pick->currentText().split(QStringLiteral("·")).first().trimmed();
        if (!name.isEmpty())
            doIt("php_extension", {{"name", name}, {"action", "install"}});
    };
    QHBoxLayout *lay = row({pick, button("설치", install, "primary")});
    lay->setStretch(0, 1);
    form->addLayout(lay);
    log = new QPlainTextEdit;
    log->setReadOnly(true);
    log->setFont(QFontDatabase::systemFont(QFontDatabase::FixedFont));
    log->setFixedHeight(170);
    form->addWidget(log);
    QStringList builtin;
    for (const QJsonValue &v : p["extensions"].toArray()) {
        QJsonObject x = v.toObject();
        QString n = x["name"].toString();
        if (x["builtin"].toBool()) {
            builtin << n;
            continue;
        }
        auto *c = new QCheckBox(n);
        c->setChecked(x["on"].toBool());
        connect(c, &QCheckBox::toggled, c, [this, n](bool on) { doIt("php_extension", {{"name", n}, {"action", on ? "enable" : "disable"}}); });
        QList<QWidget *> parts{c};
        if (n != "opcache")
            parts << button("지우기", [this, n] { uninstall(n); });
        form->addLayout(row(parts, 1));
    }
    form->addWidget(label(QStringLiteral("PHP 에 들어 있는 확장 %1개").arg(builtin.size()), "section"));
    form->addWidget(label(builtin.join(", "), "muted", true));
}

void ApacheDialog::uninstall(const QString &name) {
    if (QMessageBox::question(this, "확장 지우기", QStringLiteral("%1 확장을 지울까요? 다시 설치할 수 있습니다.").arg(name)) == QMessageBox::Yes)
        doIt("php_extension", {{"name", name}, {"action", "uninstall"}});
}

void ApacheDialog::showJob(const QJsonObject &j) {
    if (!log)
        return;
    log->setVisible(truthy(j["name"]));
    if (log->toPlainText() != j["log"].toString()) {
        log->setPlainText(j["log"].toString());
        log->verticalScrollBar()->setValue(log->verticalScrollBar()->maximum());
    }
}

void ApacheDialog::poll() {
    // 설치가 끝날 때까지 나오는 글을 이어서 보여 줌
    inBackground(this, [] { return Backend::post("php_job").toObject(); }, [this](const QJsonObject &j) {
        if (j["running"].toBool())
            return showJob(j);
        if (timer->isActive()) {
            timer->stop();
            load();
        }
    }, [](const QString &) {});
}
