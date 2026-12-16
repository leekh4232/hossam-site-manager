// Apache 의 가상 호스트, 서버 설정, 모듈과 PHP 설정, 확장을 다루는 창(hsm/gui_apache.py)
#pragma once

#include "backend.h"
#include "common.h"

#include <optional>

class QCheckBox;
class QPlainTextEdit;
class QTabWidget;
class QTimer;

// 자주 쓰는 확장. 이름을 직접 적어도 됨
extern const QList<QPair<QString, QString>> POPULAR;

// php_schema 를 못 받을 때 쓰는 PHP 설정 항목(hsm/php.py 의 SETTINGS). 차례가 화면의 차례
extern const QList<PhpField> SETTINGS;

class VhostDialog : public Form {
public:
    VhostDialog(QWidget *parent, const std::optional<QJsonObject> &v);
    QJsonObject values();

private:
    void failed(const QString &message);
    void doSave();
    void doRemove();
    std::optional<QJsonObject> v;
    QLineEdit *name, *port, *root, *aliases, *cert, *key;
    QCheckBox *htaccess, *indexes, *tls;
    QLabel *fail;
    QPushButton *save;
};

class ApacheDialog : public Form {
public:
    explicit ApacheDialog(QWidget *parent);
    void say(const QString &message = QString());
    void load();
    void showData(const QJsonObject &d, const QString &message = QString());

    QTabWidget *tabs;

private:
    void doIt(const QString &name, const QJsonObject &args);
    void done(const QString &message);
    int scrollValue() const;
    void server(const QJsonObject &d);
    void switches(const QList<std::tuple<QString, bool, std::function<void(bool)>>> &items, int columns);
    void modules(const QJsonObject &d);
    bool phpProblem(const QJsonObject &p);
    void php(const QJsonObject &d);
    void extensions(const QJsonObject &d);
    void uninstall(const QString &name);
    void job(const QJsonObject &j);
    void poll();

    QJsonObject data;
    QList<PhpField> schema;  // php_schema. 처음 열 때 한 번 받음
    bool busy = false;
    QLabel *state, *note, *foot;
    QList<QPair<QString, QPushButton *>> controls;
    QPlainTextEdit *log = nullptr;
    QTimer *timer;
};
