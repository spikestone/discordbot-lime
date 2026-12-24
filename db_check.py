import sqlite3
con = sqlite3.connect('data/discord-bot.db')
for name, sql in con.execute("SELECT name, sql FROM sqlite_master WHERE type='table' AND name IN ('moderation_config','server','module','automod_rule','dashboard_user_role','session','server_stat','xp_config')"):
    print('===', name, '===')
    print(sql)
    print()
print('=== applied migrations ===')
try:
    for row in con.execute('SELECT version, applied_on FROM _sqlx_migrations ORDER BY version'):
        print(row)
except Exception as e:
    print('no _sqlx_migrations:', e)
